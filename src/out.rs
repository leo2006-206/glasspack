//! Writing JSON and shortened text.
use std::io::Write;

/// A JSON string; bytes that are not UTF-8 become U+FFFD.
pub fn string(o: &mut Vec<u8>, b: &[u8]) {
    o.push(b'"');
    for part in b.utf8_chunks() {
        let mut from = 0; let s = part.valid().as_bytes();
        for (i, &c) in s.iter().enumerate() {
            if c >= 32 && c != b'"' && c != b'\\' { continue }
            o.extend_from_slice(&s[from..i]); from = i + 1;
            match c { b'"' => o.extend_from_slice(b"\\\""), b'\\' => o.extend_from_slice(b"\\\\"), b'\n' => o.extend_from_slice(b"\\n"), b'\t' => o.extend_from_slice(b"\\t"), b'\r' => o.extend_from_slice(b"\\r"), _ => { let _ = write!(o, "\\u{c:04x}"); } }
        }
        o.extend_from_slice(&s[from..]);
        if !part.invalid().is_empty() { o.extend_from_slice("\u{fffd}".as_bytes()) }
    }
    o.push(b'"');
}
fn base64(o: &mut Vec<u8>, b: &[u8]) {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for c in b.chunks(3) {
        let x = (c[0] as usize) << 16 | (*c.get(1).unwrap_or(&0) as usize) << 8 | *c.get(2).unwrap_or(&0) as usize;
        for k in 0..4 { o.push(if k <= c.len() { T[x >> (18 - 6 * k) & 63] } else { b'=' }) }
    }
}
/// Writes one JSON object field by field.
pub struct Obj<'a> { pub o: &'a mut Vec<u8>, any: bool }
impl<'a> Obj<'a> {
    pub fn new(o: &'a mut Vec<u8>) -> Self { o.push(b'{'); Obj { o, any: false } }
    pub fn key(&mut self, k: &[u8]) -> &mut Vec<u8> { if self.any { self.o.push(b',') } self.any = true; string(self.o, k); self.o.push(b':'); self.o }
    pub fn str(&mut self, k: &str, v: &[u8]) -> &mut Self {
        string(self.key(k.as_bytes()), v);
        if std::str::from_utf8(v).is_err() { let o = self.key(format!("{k}_base64").as_bytes()); o.push(b'"'); base64(o, v); o.push(b'"') } // the exact bytes
        self
    }
    pub fn num(&mut self, k: &str, v: u64) -> &mut Self { let _ = write!(self.key(k.as_bytes()), "{v}"); self }
    pub fn raw(&mut self, k: &str, v: &str) -> &mut Self { self.key(k.as_bytes()).extend_from_slice(v.as_bytes()); self }
    pub fn end(self) { self.o.push(b'}') }
    pub fn line(self) { self.o.extend_from_slice(b"}\n") }
}

/// At most about `width` bytes of `b`, around position `at`: the range, moved to character borders.
pub fn window(b: &[u8], at: usize, width: usize) -> (usize, usize) {
    if b.len() <= width { return (0, b.len()) }
    let inside = |i: usize| i > 0 && i < b.len() && b[i] & 0xC0 == 0x80;
    let mut s = at.saturating_sub(width / 4).min(b.len() - width); let mut e = s + width;
    for _ in 0..3 { if inside(s) { s += 1 } if inside(e) { e -= 1 } }
    (s, e)
}
