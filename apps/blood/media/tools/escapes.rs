// Every range of characters Rust's `{:?}` writes as `\u{…}`.
fn main() {
    let mut start: Option<u32> = None;
    let mut out = Vec::new();
    for cp in 0..=0x10FFFFu32 {
        let escaped = match char::from_u32(cp) {
            Some(c) => format!("{c:?}").starts_with("'\\u{"),
            None => false,
        };
        match (escaped, start) {
            (true, None) => start = Some(cp),
            (false, Some(s)) => { out.push((s, cp - 1)); start = None; }
            _ => {}
        }
    }
    if let Some(s) = start { out.push((s, 0x10FFFF)); }
    for (a, b) in out { println!("{a:x} {b:x}"); }
}
