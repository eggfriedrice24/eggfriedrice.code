//! The draws and the text split that both seeded corpora use. A change here changes
//! both corpora, so it needs a new version of each.

use efr_stdx::rng::Rng as _;

use crate::TestRng;

/// A number below `n` (0 when `n` is 0).
pub(crate) fn below(rng: &TestRng, n: u64) -> u64 {
    rng.next_u64() % n.max(1)
}

/// An id in the text form of a UUIDv7 at `millis`, with random bits from `rng` mixed
/// with `number`, so two ids of one millisecond differ.
pub(crate) fn id<T: std::str::FromStr>(rng: &TestRng, millis: u64, number: u64) -> T
where
    T::Err: std::fmt::Debug,
{
    let random = rng.next_u64();
    let text = format!(
        "{:08x}-{:04x}-7{:03x}-8{:03x}-{:012x}",
        millis >> 16,
        millis & 0xffff,
        random & 0xfff,
        (random >> 12) & 0xfff,
        ((random >> 24) ^ number) & 0xffff_ffff_ffff,
    );
    match text.parse() {
        Ok(id) => id,
        Err(error) => unreachable!("a UUIDv7 in its text form parses: {error:?}"),
    }
}

/// `text` in parts of about `size` bytes, each ending on a character boundary.
pub(crate) fn chunks(text: &str, size: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = size.max(1).min(rest.len());
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        let (part, tail) = rest.split_at(end);
        parts.push(part);
        rest = tail;
    }
    parts
}
