//! `wasmhost`'s replacements in a forwarded response (#5199): a value is
//! found wherever the body is cut, and nothing else is changed. The same
//! through a program, on both of its targets, is
//! tests/wasmhost_replace_test.rs's.
#![cfg(feature = "wasmhost")]
use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use almide_rt_core::wasmhost_core::{Replaced, Replacements};
use http::{HeaderMap, HeaderValue};
use hyper::body::{Body, Bytes, Frame};

/// A body that arrives as these pieces, each after one poll that has nothing.
struct Pieces {
    frames: VecDeque<Frame<Bytes>>,
    waited: bool,
}

impl Body for Pieces {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.waited = !self.waited;
        if self.waited {
            return Poll::Pending;
        }
        Poll::Ready(self.frames.pop_front().map(Ok))
    }
}

fn pairs(of: &[(&str, &str)]) -> Arc<Replacements> {
    Arc::new(Replacements::new(of.iter().map(|(value, with)| (value.as_bytes().to_vec(), with.as_bytes().to_vec())).collect()))
}

/// What the guest reads of `pieces`, piece by piece, and the trailers.
fn read(pieces: &[&[u8]], trailers: Option<HeaderMap>, with: &Arc<Replacements>) -> (Vec<Vec<u8>>, Option<HeaderMap>) {
    let frames = pieces.iter().map(|piece| Frame::data(Bytes::copy_from_slice(piece))).chain(trailers.map(Frame::trailers)).collect();
    let mut body = Replaced::new(Pieces { frames, waited: false }, with.clone());
    let mut context = Context::from_waker(Waker::noop());
    let (mut out, mut after) = (Vec::new(), None);
    loop {
        match Pin::new(&mut body).poll_frame(&mut context) {
            Poll::Pending => {}
            Poll::Ready(None) => return (out, after),
            Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                Ok(data) => {
                    assert!(after.is_none(), "data after the trailers");
                    out.push(data.to_vec());
                }
                Err(frame) => after = frame.into_trailers().ok(),
            },
            Poll::Ready(Some(Err(never))) => match never {},
        }
    }
}

fn text(pieces: &[&[u8]], with: &Arc<Replacements>) -> String {
    String::from_utf8(read(pieces, None, with).0.concat()).unwrap()
}

#[test]
fn a_value_is_replaced_wherever_the_body_is_cut() {
    let with = pairs(&[("s3cr3t", "placeholder"), ("s3", "S"), ("", "never")]);
    let body = b"s3cr3t, s3cr3 s3cr3ts3cr3t; s3cr3t";
    let want = "placeholder, Scr3 placeholderplaceholder; placeholder";
    assert_eq!(text(&[body], &with), want);
    for first in 0..=body.len() {
        for second in first..=body.len() {
            assert_eq!(text(&[&body[..first], &body[first..second], &body[second..]], &with), want, "cut at {first} and {second}");
        }
    }
    let bytes: Vec<&[u8]> = body.chunks(1).collect();
    assert_eq!(text(&bytes, &with), want, "one byte at a time");
}

#[test]
fn what_was_written_is_not_read_again_and_what_is_no_value_is_not_changed() {
    assert_eq!(text(&[b"a", b"aa"], &pairs(&[("a", "aa")])), "aaaaaa");
    assert_eq!(text(&[b"ab", b"ba"], &pairs(&[("a", "b"), ("b", "a")])), "baab");
    let with = pairs(&[("value", "X")]);
    assert_eq!(text(&[b"val", b"valval", b"u"], &with), "valvalvalu", "a value begun and not finished");
    assert_eq!(text(&[], &with), "");
    assert_eq!(text(&[b"anything"], &pairs(&[])), "anything");
    assert!(pairs(&[("", "x")]).is_empty());
}

#[test]
fn a_body_goes_on_as_it_arrives() {
    // Only what could still become a value waits for the next piece.
    let with = pairs(&[("value", "X")]);
    let (out, _) = read(&[b"one va", b"n two value", b" three"], None, &with);
    assert_eq!(out, [&b"one "[..], b"van two X", b" three"]);
}

#[test]
fn trailers_are_replaced_and_come_after_what_was_held() {
    let with = pairs(&[("value", "X")]);
    let mut trailers = HeaderMap::new();
    trailers.insert("x-echo", HeaderValue::from_static("the value"));
    let (out, after) = read(&[b"one va"], Some(trailers), &with);
    assert_eq!(out.concat(), b"one va");
    assert_eq!(after.unwrap()["x-echo"], "the X");
}
