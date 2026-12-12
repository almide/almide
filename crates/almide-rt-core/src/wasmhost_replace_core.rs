// wasmhost_core's replacements: values a forwarded request's response must
// not bring to the guest, put back as something else on their way in
// (#5199). `include!`d inside wasmhost_core.rs's `almide_wasmhost` module, so
// it shares that module's imports and types; inlined at embed time like every
// runtime `include!`.
//
// A response is read once, from its first byte to its last: at each place the
// longest value that starts there is replaced, and what was written in its
// place is not read again. A body is replaced as it streams. Bytes a value
// could still begin with are held back until the next piece decides, so a
// value cut anywhere is found, and a body with nothing to replace is delayed
// by less than one value.

    /// The values of one forward, longest first, each with what replaces it.
    pub struct Replacements {
        pairs: Vec<(Vec<u8>, Vec<u8>)>,
        /// Whether a value starts with this byte. Boxed: a reply that forwards
        /// carries one, and the other replies are small.
        starts: Box<[bool; 256]>,
    }

    impl Replacements {
        /// An empty value would match everywhere, and is left out.
        pub fn new(pairs: Vec<(Vec<u8>, Vec<u8>)>) -> Replacements {
            let mut pairs: Vec<_> = pairs.into_iter().filter(|(value, _)| !value.is_empty()).collect();
            pairs.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
            let mut starts = Box::new([false; 256]);
            for (value, _) in &pairs {
                starts[usize::from(value[0])] = true;
            }
            Replacements { pairs, starts }
        }

        /// The pairs as a policy function gives them: cells (each an i64 LE
        /// length and that many bytes), a value and then its replacement.
        /// `None` is no such frame.
        fn from_cells(mut cells: &[u8]) -> Option<Replacements> {
            let mut items = Vec::new();
            while !cells.is_empty() {
                let (head, tail) = cells.split_at_checked(8)?;
                let length = usize::try_from(i64::from_le_bytes(head.try_into().ok()?)).ok()?;
                let (item, rest) = tail.split_at_checked(length)?;
                items.push(item.to_vec());
                cells = rest;
            }
            let mut pairs = Vec::new();
            let mut items = items.into_iter();
            while let Some(value) = items.next() {
                pairs.push((value, items.next()?));
            }
            Some(Replacements::new(pairs))
        }

        pub fn is_empty(&self) -> bool {
            self.pairs.is_empty()
        }

        /// Whether a replaced text can have another length than it had.
        fn resizes(&self) -> bool {
            self.pairs.iter().any(|(value, with)| value.len() != with.len())
        }

        /// `text` replaced, and how much of it was read: all of it when
        /// `last`, and otherwise up to where a value could begin whose rest
        /// is still to come.
        fn read(&self, text: &[u8], last: bool) -> (Vec<u8>, usize) {
            let mut out = Vec::with_capacity(text.len());
            let mut at = 0;
            while let Some(skipped) = text[at..].iter().position(|byte| self.starts[usize::from(*byte)]) {
                out.extend_from_slice(&text[at..at + skipped]);
                at += skipped;
                let rest = &text[at..];
                // Longest first, so a value cut here goes before a shorter
                // one that is whole.
                let found = self.pairs.iter().find(|(value, _)| rest.starts_with(value) || (!last && value.starts_with(rest)));
                match found {
                    Some((value, with)) if rest.len() >= value.len() => {
                        out.extend_from_slice(with);
                        at += value.len();
                    }
                    Some(_) => return (out, at),
                    None => {
                        out.push(rest[0]);
                        at += 1;
                    }
                }
            }
            out.extend_from_slice(&text[at..]);
            (out, text.len())
        }

        fn whole(&self, text: &[u8]) -> Vec<u8> {
            self.read(text, true).0
        }

        /// Replaces the values in each header's value. A header whose name
        /// holds one, or whose value is none once replaced, is left out.
        fn headers(&self, headers: &mut http::HeaderMap) {
            let replaced = headers
                .iter()
                .filter(|(name, _)| self.whole(name.as_str().as_bytes()) == name.as_str().as_bytes())
                .filter_map(|(name, value)| Some((name.clone(), http::HeaderValue::from_bytes(&self.whole(value.as_bytes())).ok()?)))
                .collect();
            *headers = replaced;
        }
    }

    /// A response's body, its values replaced as it streams.
    pub struct Replaced<B> {
        inner: B,
        with: Arc<Replacements>,
        held: Vec<u8>,
        /// What follows the body, once it has ended: its trailers, if any.
        ended: Option<Option<http::HeaderMap>>,
    }

    impl<B> Replaced<B> {
        pub fn new(inner: B, with: Arc<Replacements>) -> Replaced<B> {
            Replaced { inner, with, held: Vec::new(), ended: None }
        }
    }

    impl<B: Body<Data = Bytes> + Unpin> Body for Replaced<B> {
        type Data = Bytes;
        type Error = B::Error;

        fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
            let this = self.get_mut();
            loop {
                if let Some(trailers) = &mut this.ended {
                    if !this.held.is_empty() {
                        let rest = this.with.whole(&std::mem::take(&mut this.held));
                        return Poll::Ready(Some(Ok(Frame::data(Bytes::from(rest)))));
                    }
                    return Poll::Ready(trailers.take().map(|trailers| Ok(Frame::trailers(trailers))));
                }
                match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
                    None => this.ended = Some(None),
                    Some(Err(error)) => return Poll::Ready(Some(Err(error))),
                    Some(Ok(frame)) => match frame.into_data() {
                        Ok(data) => {
                            this.held.extend_from_slice(&data);
                            let (out, read) = this.with.read(&this.held, false);
                            this.held.drain(..read);
                            if !out.is_empty() {
                                return Poll::Ready(Some(Ok(Frame::data(Bytes::from(out)))));
                            }
                        }
                        // Trailers end the body: what is held goes first.
                        Err(frame) => {
                            let mut trailers = frame.into_trailers().unwrap_or_default();
                            this.with.headers(&mut trailers);
                            this.ended = Some(Some(trailers));
                        }
                    },
                }
            }
        }

        fn is_end_stream(&self) -> bool {
            match &self.ended {
                Some(trailers) => self.held.is_empty() && trailers.is_none(),
                None => self.held.is_empty() && self.inner.is_end_stream(),
            }
        }
    }

    /// A forwarded request as it is sent when its response is read for values:
    /// the answer is asked for unencoded and whole. A value inside a compressed
    /// body would not be seen, nor one that a guest takes in parts, half of it
    /// in each of two answers, so what asks for either is left out.
    fn ask_whole(headers: &mut http::HeaderMap) {
        for part in ["range", "if-range", "a-im", "te"] {
            headers.remove(part);
        }
        headers.insert(http::header::ACCEPT_ENCODING, http::HeaderValue::from_static("identity"));
    }

    /// Whether a response carries a part of what was asked for: 206, 226 (the
    /// difference from an earlier one), or one that says which part it is.
    fn is_part(response: &http::response::Parts) -> bool {
        matches!(response.status.as_u16(), 206 | 226) || response.headers.contains_key(http::header::CONTENT_RANGE)
    }

    /// The response with its values replaced, or the error when its body is
    /// encoded or a part of one all the same and cannot be read for them. `content-length` is
    /// left out where the body's length may change.
    fn replace_in<B: Body<Data = Bytes> + Unpin>(response: http::Response<B>, with: Arc<Replacements>) -> Result<http::Response<Replaced<B>>, HttpError> {
        let (mut parts, body) = response.into_parts();
        let other_than = |plain: &'static [u8]| move |value: &http::HeaderValue| !value.as_bytes().trim_ascii().is_empty() && !value.as_bytes().trim_ascii().eq_ignore_ascii_case(plain);
        let encoded = parts.headers.get_all(http::header::CONTENT_ENCODING).iter().any(other_than(b"identity")) || parts.headers.get_all(http::header::TRANSFER_ENCODING).iter().any(other_than(b"chunked"));
        if !body.is_end_stream() && encoded {
            return Err(HttpError::InternalError(Some("the response's body is encoded, so its values cannot be replaced".to_string())));
        }
        if is_part(&parts) {
            return Err(HttpError::InternalError(Some("the response is a part of one, so its values cannot be replaced".to_string())));
        }
        with.headers(&mut parts.headers);
        if with.resizes() && !body.is_end_stream() {
            parts.headers.remove(http::header::CONTENT_LENGTH);
        }
        Ok(http::Response::from_parts(parts, Replaced::new(body, with)))
    }
