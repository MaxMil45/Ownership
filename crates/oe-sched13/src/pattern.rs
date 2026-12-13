//! A small case-insensitive pattern matcher (std only, ADR 0001), enough for
//! the registered `activist.new_13d_by_intent@1` rules and the cover-page
//! labels: literals, `.`, `\w`, `\s`, `\d`, groups with `|`, and the
//! quantifiers `?`, `*`, `+`, `{m,n}` (greedy, backtracking). A search finds
//! the pattern anywhere in the text, like PostgreSQL's `~*`.

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Word,
    Space,
    Digit,
    Group(Vec<Vec<Node>>),
    Repeat(Box<Node>, usize, usize),
}

/// A compiled pattern.
#[derive(Debug, Clone)]
pub struct Pattern {
    seq: Vec<Node>,
}

impl Pattern {
    /// Compiles a pattern. Panics on a malformed one: patterns are constants.
    pub fn new(src: &str) -> Pattern {
        let chars: Vec<char> = src.chars().collect();
        let mut pos = 0;
        let alts = parse_alts(&chars, &mut pos);
        assert!(pos == chars.len(), "unbalanced pattern {src:?}");
        let seq = if alts.len() == 1 {
            alts.into_iter().next().unwrap()
        } else {
            vec![Node::Group(alts)]
        };
        Pattern { seq }
    }

    /// The first match in `text` as (start, end) char offsets of `chars`.
    pub fn find_chars(&self, chars: &[char]) -> Option<(usize, usize)> {
        for start in 0..=chars.len() {
            let mut end = None;
            if seq_match(&self.seq, chars, start, &mut |j| {
                end = Some(j);
                true
            }) {
                return end.map(|e| (start, e));
            }
        }
        None
    }

    /// The first match in `text` as byte offsets.
    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        let (chars, offsets) = lower_chars(text);
        self.find_chars(&chars)
            .map(|(s, e)| (offsets[s], offsets[e]))
    }

    pub fn is_match(&self, text: &str) -> bool {
        let (chars, _) = lower_chars(text);
        self.find_chars(&chars).is_some()
    }
}

/// Lower-cased characters and the byte offset of each (plus the end).
fn lower_chars(text: &str) -> (Vec<char>, Vec<usize>) {
    let mut chars = Vec::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        chars.push(lower(c));
        offsets.push(i);
    }
    offsets.push(text.len());
    (chars, offsets)
}

fn lower(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn parse_alts(p: &[char], pos: &mut usize) -> Vec<Vec<Node>> {
    let mut alts = vec![Vec::new()];
    while *pos < p.len() {
        let c = p[*pos];
        match c {
            ')' => break,
            '|' => {
                *pos += 1;
                alts.push(Vec::new());
                continue;
            }
            _ => {}
        }
        *pos += 1;
        let atom = match c {
            '(' => {
                let inner = parse_alts(p, pos);
                assert!(*pos < p.len() && p[*pos] == ')', "missing ')'");
                *pos += 1;
                Node::Group(inner)
            }
            '.' => Node::Any,
            '\\' => {
                let e = p[*pos];
                *pos += 1;
                match e {
                    'w' => Node::Word,
                    's' => Node::Space,
                    'd' => Node::Digit,
                    other => Node::Char(lower(other)),
                }
            }
            other => Node::Char(lower(other)),
        };
        let node = match p.get(*pos) {
            Some('?') => {
                *pos += 1;
                Node::Repeat(Box::new(atom), 0, 1)
            }
            Some('*') => {
                *pos += 1;
                Node::Repeat(Box::new(atom), 0, usize::MAX)
            }
            Some('+') => {
                *pos += 1;
                Node::Repeat(Box::new(atom), 1, usize::MAX)
            }
            Some('{') => {
                let close = p[*pos..]
                    .iter()
                    .position(|&c| c == '}')
                    .expect("missing '}'")
                    + *pos;
                let body: String = p[*pos + 1..close].iter().collect();
                let (lo, hi) = match body.split_once(',') {
                    Some((a, b)) => (a.trim().parse().unwrap(), b.trim().parse().unwrap()),
                    None => {
                        let n = body.trim().parse().unwrap();
                        (n, n)
                    }
                };
                *pos = close + 1;
                Node::Repeat(Box::new(atom), lo, hi)
            }
            _ => atom,
        };
        alts.last_mut().unwrap().push(node);
    }
    alts
}

fn seq_match(seq: &[Node], t: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
    match seq.split_first() {
        None => k(i),
        Some((n, rest)) => node_match(n, t, i, &mut |j| seq_match(rest, t, j, k)),
    }
}

fn one(n: &Node, c: char) -> bool {
    match n {
        Node::Char(x) => *x == c,
        Node::Any => true,
        Node::Word => c.is_alphanumeric() || c == '_',
        Node::Space => c.is_whitespace(),
        Node::Digit => c.is_ascii_digit(),
        _ => false,
    }
}

fn node_match(n: &Node, t: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
    match n {
        Node::Group(alts) => alts.iter().any(|a| seq_match(a, t, i, k)),
        Node::Repeat(inner, lo, hi) => repeat(inner, *lo, *hi, 0, t, i, k),
        single => i < t.len() && one(single, t[i]) && k(i + 1),
    }
}

fn repeat(
    inner: &Node,
    lo: usize,
    hi: usize,
    count: usize,
    t: &[char],
    i: usize,
    k: &mut dyn FnMut(usize) -> bool,
) -> bool {
    // Single-character atoms: count the run once, then back off (fast path).
    if !matches!(inner, Node::Group(_) | Node::Repeat(..)) {
        let mut n = 0;
        while n < hi && i + n < t.len() && one(inner, t[i + n]) {
            n += 1;
        }
        let mut m = n;
        loop {
            if m >= lo && k(i + m) {
                return true;
            }
            if m == 0 {
                return false;
            }
            m -= 1;
        }
    }
    if count < hi
        && node_match(inner, t, i, &mut |j| {
            j != i && repeat(inner, lo, hi, count + 1, t, j, k)
        })
    {
        return true;
    }
    count >= lo && k(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_like_a_case_insensitive_search() {
        let p = Pattern::new(r"nominat\w*.{0,80}(director|board|candidate)");
        assert!(p.is_match("We may NOMINATE one or more persons to the Board."));
        assert!(!p.is_match("nominated nobody"));
        assert!(Pattern::new(r"special (general )?meeting").is_match("a special meeting"));
        assert!(Pattern::new(r"special (general )?meeting").is_match("special general meeting"));
        assert!(Pattern::new(r"spin-?off").is_match("the spinoff"));
        assert!(
            Pattern::new(r"serves? as (a |the )?(director|officer)").is_match("serve as director")
        );
        assert_eq!(Pattern::new(r"b+c").find("aabbbcd"), Some((2, 6)));
        assert_eq!(Pattern::new(r"\d{2}").find("a1b23"), Some((3, 5)));
        assert!(Pattern::new(r"x(ab)*y").is_match("xababy"));
        assert!(!Pattern::new(r"a.{0,2}b").is_match("a123b"));
    }
}
