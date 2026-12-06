use super::*;

/// The matchers before they were made linear: the references their results must equal.
fn reference_segment(pattern: &[u8], name: &[u8]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some((b'*', rest)) => (0..=name.len()).any(|at| reference_segment(rest, &name[at..])),
        Some((byte, rest)) => name.first() == Some(byte) && reference_segment(rest, &name[1..]),
    }
}

fn reference_walk(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => true,
        Some((&"**", rest)) => (0..=path.len()).any(|at| reference_walk(rest, &path[at..])),
        Some((part, rest)) => path.split_first().is_some_and(|(name, below)| {
            reference_segment(part.as_bytes(), name.as_bytes()) && reference_walk(rest, below)
        }),
    }
}

struct Cases(u64);
impl Cases {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

#[test]
fn segments_agree_with_their_reference_on_generated_names() {
    let mut cases = Cases(0x853c_49e6_748f_ea9b);
    let alphabet = b"ab*";
    for _ in 0..30_000 {
        let pattern: Vec<u8> = (0..cases.next(9))
            .map(|_| alphabet[cases.next(3)])
            .collect();
        let name: Vec<u8> = (0..cases.next(9))
            .map(|_| alphabet[cases.next(2)])
            .collect();
        assert_eq!(
            segment(&pattern, &name),
            reference_segment(&pattern, &name),
            "{:?} against {:?}",
            String::from_utf8_lossy(&pattern),
            String::from_utf8_lossy(&name)
        );
    }
}

#[test]
fn coverage_agrees_with_its_reference_on_generated_paths() {
    let mut cases = Cases(0xda94_2042_e4dd_58b5);
    let patterns = ["**", "*", "a", "a*", "*b", "src"];
    let parts = ["a", "b", "ab", "src"];
    for _ in 0..20_000 {
        let pattern: Vec<&str> = (0..cases.next(6))
            .map(|_| patterns[cases.next(6)])
            .collect();
        let path: Vec<&str> = (0..cases.next(7)).map(|_| parts[cases.next(4)]).collect();
        assert_eq!(
            walk(&pattern, &path),
            reference_walk(&pattern, &path),
            "{pattern:?} against {path:?}"
        );
    }
}

#[test]
fn adversarial_scopes_are_judged_at_once() {
    let stars = format!("{}*b", "*a".repeat(200));
    assert!(!covers(&stars, &"a".repeat(4096)));
    let deep = format!("{}never", "**/".repeat(60));
    assert!(!covers(&deep, &("a/".repeat(300) + "x")));
    assert!(covers(
        &format!("{}x", "**/".repeat(60)),
        &("a/".repeat(300) + "x")
    ));
}
