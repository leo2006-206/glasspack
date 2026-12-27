//! forge IN OUT WHAT...: writes an archive that this glasspack would not; see tests/forge/mod.rs.
#[path = "../tests/forge/mod.rs"] mod forge;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect(); let f = std::fs::read(&a[0]).unwrap();
    if a[1] == "show" { let p = forge::Parts::of(&f); for (i, s) in p.streams.iter().enumerate() { println!("{i:2} {:7} bytes  {:02x?}", s.len(), &s[..s.len().min(24)]) } return }
    std::fs::write(&a[1], forge::forge(&f, &a[2..].iter().map(|s| &s[..]).collect::<Vec<_>>())).unwrap()
}
