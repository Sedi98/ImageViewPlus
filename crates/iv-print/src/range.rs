//! "All, or 1-3, 5": which sheets of a job are wanted.

/// The wanted sheets out of `total`, as indices from 0, ascending. `None` when the text is not a
/// range or selects nothing.
pub(crate) fn select(text: &str, total: usize) -> Option<Vec<usize>> {
    let mut parts = text.split([',', ';', ' ', '\t']).filter(|p| !p.is_empty()).peekable();
    if parts.peek().is_none() {
        return Some((0..total).collect());
    }
    let mut wanted = vec![false; total];
    for part in parts {
        let (first, last) = match part.split_once('-') {
            None => {
                let n = number(part)?;
                (n, n)
            }
            Some(("", "")) => return None,
            Some((from, to)) => (
                if from.is_empty() { 1 } else { number(from)? },
                if to.is_empty() { usize::MAX } else { number(to)? },
            ),
        };
        if first > last {
            return None;
        }
        for sheet in wanted.iter_mut().take(last).skip(first - 1) {
            *sheet = true;
        }
    }
    let selected: Vec<usize> = wanted.iter().enumerate().filter_map(|(i, &w)| w.then_some(i)).collect();
    (!selected.is_empty()).then_some(selected)
}

/// A sheet number from 1; one too long to hold is simply past the end.
fn number(text: &str) -> Option<usize> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = text.parse().unwrap_or(usize::MAX);
    (n > 0).then_some(n)
}
