const ALMIDE_ALPHABET_PREFIX: &[u8; 62] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

const ALMIDE_STD_ALPHABET: [u8; 64] = build_alphabet(b'+', b'/');
const ALMIDE_URL_ALPHABET: [u8; 64] = build_alphabet(b'-', b'_');

const ALMIDE_PAD: u8 = b'=';

const fn build_alphabet(s62: u8, s63: u8) -> [u8; 64] {
    let mut out = [0u8; 64];
    let mut i = 0;
    while i < 62 {
        out[i] = ALMIDE_ALPHABET_PREFIX[i];
        i += 1;
    }
    out[62] = s62;
    out[63] = s63;
    out
}

fn encode_with(b: &[u8], alphabet: &[u8; 64]) -> String {
    let mut out = AlmideList::with_capacity(b.len().div_ceil(3) * 4);
    let mut chunks = b.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(alphabet[((n >> 18) & 0x3f) as usize]);
        out.push(alphabet[((n >> 12) & 0x3f) as usize]);
        out.push(alphabet[((n >> 6) & 0x3f) as usize]);
        out.push(alphabet[(n & 0x3f) as usize]);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(alphabet[((n >> 18) & 0x3f) as usize]);
            out.push(alphabet[((n >> 12) & 0x3f) as usize]);
            out.push(ALMIDE_PAD);
            out.push(ALMIDE_PAD);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(alphabet[((n >> 18) & 0x3f) as usize]);
            out.push(alphabet[((n >> 12) & 0x3f) as usize]);
            out.push(alphabet[((n >> 6) & 0x3f) as usize]);
            out.push(ALMIDE_PAD);
        }
        _ => {}
    }
    out.into_iter().map(char::from).collect()
}

fn decode_char(c: u8, s62: u8, s63: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        _ if c == s62 => Some(62),
        _ if c == s63 => Some(63),
        _ => None,
    }
}

const ALMIDE_ERR_CHAR: &str = "invalid base64 character";
const ALMIDE_ERR_PAD: &str = "invalid base64 padding";
const ALMIDE_ERR_BITS: &str = "invalid base64 trailing bits";

fn decode_str(s: &str, s62: u8, s63: u8) -> Result<AlmideList<u8>, String> {
    let bytes = s.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(format!("invalid base64 length: {}", s.len()));
    }
    let pad = bytes.iter().rev().take_while(|&&b| b == ALMIDE_PAD).count();
    if pad > 2 {
        return Err(ALMIDE_ERR_PAD.to_string());
    }
    let body = &bytes[..bytes.len() - pad];
    let vals = body
        .iter()
        .map(|&c| decode_char(c, s62, s63))
        .collect::<Option<AlmideList<u8>>>()
        .ok_or_else(|| ALMIDE_ERR_CHAR.to_string())?;
    let dropped = match pad { 1 => 0x03, 2 => 0x0f, _ => 0 };
    if vals.last().is_some_and(|&v| v & dropped != 0) {
        return Err(ALMIDE_ERR_BITS.to_string());
    }

    let mut out = AlmideList::with_capacity(vals.len() / 4 * 3 + 2);
    let mut chunks = vals.chunks_exact(4);
    for q in &mut chunks {
        out.push((q[0] << 2) | (q[1] >> 4));
        out.push((q[1] << 4) | (q[2] >> 2));
        out.push((q[2] << 6) | q[3]);
    }
    let rem = chunks.remainder();
    if rem.len() >= 2 {
        out.push((rem[0] << 2) | (rem[1] >> 4));
    }
    if rem.len() == 3 {
        out.push((rem[1] << 4) | (rem[2] >> 2));
    }
    Ok(out)
}

pub fn almide_rt_base64_encode(b: &AlmideList<u8>) -> AlmideString { let __almide_out: String = encode_with(b, &ALMIDE_STD_ALPHABET); __almide_out.into() }

pub fn almide_rt_base64_encode_url(b: &AlmideList<u8>) -> AlmideString { let __almide_out: String = encode_with(b, &ALMIDE_URL_ALPHABET); __almide_out.into() }

pub fn almide_rt_base64_decode(s: &str) -> Result<AlmideList<u8>, AlmideString> { let __almide_r: Result<AlmideList<u8>, String> = (|| { decode_str(s, b'+', b'/') })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_base64_decode_url(s: &str) -> Result<AlmideList<u8>, AlmideString> { let __almide_r: Result<AlmideList<u8>, String> = (|| { decode_str(s, b'-', b'_') })(); __almide_r.map_err(Into::into) }
