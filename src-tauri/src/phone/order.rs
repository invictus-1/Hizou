//! Names in the order people expect: "2" before "10", and capitals don't matter.

use std::cmp::Ordering;

fn digit(c: u16) -> bool {
    (48..58).contains(&c)
}

/// The number at the start, without leading zeros, and how long it is with them.
fn number(s: &[u16]) -> (&[u16], usize) {
    let end = s.iter().position(|c| !digit(*c)).unwrap_or(s.len());
    let zeros = s[..end].iter().take_while(|c| **c == 48).count().min(end.saturating_sub(1));
    (&s[zeros..end], end)
}

fn fold(c: u16) -> u32 {
    let c = char::from_u32(c.into()).unwrap_or('\u{fffd}');
    c.to_lowercase().next().unwrap_or(c) as u32
}

/// Signs, then numbers, then letters.
fn kind(c: u16) -> u8 {
    match c {
        0 => 0,
        c if digit(c) => 2,
        c if char::from_u32(c.into()).is_none_or(char::is_alphabetic) => 3,
        _ => 1,
    }
}

pub fn natural(a: &[u16], b: &[u16]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if digit(a[i]) && digit(b[j]) {
            let ((x, n), (y, m)) = (number(&a[i..]), number(&b[j..]));
            match x.len().cmp(&y.len()).then_with(|| x.cmp(y)) {
                Ordering::Equal => (i, j) = (i + n, j + m),
                o => return o,
            }
            continue;
        }
        match kind(a[i]).cmp(&kind(b[j])).then_with(|| fold(a[i]).cmp(&fold(b[j]))) {
            Ordering::Equal => (i, j) = (i + 1, j + 1),
            o => return o,
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_people_count() {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut v = ["b", "Clip 10", "clip 2", "_x", "clip 02b", "10", "9", "Änd", "clip", "007", "clip 2"];
        v.sort_by(|a, b| natural(&w(a), &w(b)));
        assert_eq!(v, ["_x", "007", "9", "10", "b", "clip", "clip 2", "clip 2", "clip 02b", "Clip 10", "Änd"]);
        // A total order, or sorting could panic.
        let all = ["", "a", "A", "0", "00", "1a", "a1", "a01", "é", "-", "a-", "a b", "漢字", "漢字2", "漢字10"];
        for x in all {
            for y in all {
                assert_eq!(natural(&w(x), &w(y)), natural(&w(y), &w(x)).reverse());
                for z in all {
                    if natural(&w(x), &w(y)).is_le() && natural(&w(y), &w(z)).is_le() {
                        assert!(natural(&w(x), &w(z)).is_le(), "{x} {y} {z}");
                    }
                }
            }
        }
    }
}
