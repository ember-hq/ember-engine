//! Cursors and what they edit (ADR-164). Every edit is a list of
//! [`Change`]s, one a cursor at most, made together.

/// `(line, column in characters)`.
pub(super) type Pos = (usize, usize);

/// A caret and where its selection began (itself: nothing selected).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cursor {
    pub head: Pos,
    pub anchor: Pos,
    /// The column that going up and down keeps to, past short lines.
    pub column: Option<usize>,
}

impl Cursor {
    pub fn at(head: Pos) -> Self {
        Self::over(head, head)
    }

    /// From `anchor` to `head`.
    pub fn over(anchor: Pos, head: Pos) -> Self {
        Self {
            head,
            anchor,
            column: None,
        }
    }

    pub fn start(&self) -> Pos {
        self.head.min(self.anchor)
    }

    pub fn end(&self) -> Pos {
        self.head.max(self.anchor)
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.anchor
    }
}

/// `text` in place of what is between two positions.
#[derive(Clone, Debug)]
pub(super) struct Change {
    /// The cursor that goes to the end of the new text.
    pub cursor: usize,
    pub from: Pos,
    pub to: Pos,
    pub text: String,
}

pub(super) fn char_len(s: &str) -> usize {
    s.chars().count()
}

pub(super) fn byte_at(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(b, _)| b)
}

/// Where a text put at `from` ends.
fn end_of(from: Pos, text: &str) -> Pos {
    match text.rsplit_once('\n') {
        None => (from.0, from.1 + char_len(text)),
        Some((before, last)) => (from.0 + before.matches('\n').count() + 1, char_len(last)),
    }
}

/// What `lines` hold from `from` to `to`.
pub(super) fn slice(lines: &[String], from: Pos, to: Pos) -> String {
    let cut = |l: usize, a: usize, b: usize| {
        let s = &lines[l];
        s[byte_at(s, a)..byte_at(s, b)].to_string()
    };
    if from.0 == to.0 {
        return cut(from.0, from.1, to.1);
    }
    let mut out = cut(from.0, from.1, usize::MAX);
    for line in &lines[from.0 + 1..to.0] {
        out.push('\n');
        out.push_str(line);
    }
    out.push('\n');
    out + &cut(to.0, 0, to.1)
}

/// How positions moved with an edit.
pub(super) struct Moved {
    /// `(from, to, where the new text ends)`, in the order of the text.
    done: Vec<(Pos, Pos, Pos)>,
}

impl Moved {
    /// Where what was at `p` is now; what was replaced is at the end of
    /// what replaced it.
    pub fn now(&self, p: Pos) -> Pos {
        let Some((_, to, end)) = self.done.iter().rev().find(|(from, ..)| *from <= p) else {
            return p;
        };
        if p <= *to {
            *end
        } else if p.0 == to.0 {
            (end.0, end.1 + p.1 - to.1)
        } else {
            (p.0 + end.0 - to.0, p.1)
        }
    }

    /// Where the line `l` is now, if it still begins as it did.
    pub fn line(&self, l: usize) -> Option<usize> {
        let gone = |(from, to, _): &(Pos, Pos, Pos)| from.0 < l && l <= to.0;
        if self.done.iter().any(gone) {
            return None;
        }
        let before = self.done.iter().rev().find(|(_, to, _)| to.0 < l);
        Some(before.map_or(l, |(_, to, end)| l + end.0 - to.0))
    }
}

/// Where a line of `old` is in `new`, which changed in one stretch; none
/// for one that is in the stretch.
pub(super) fn line_between(
    old: &[String],
    new: &[String],
) -> impl Fn(usize) -> Option<usize> + use<> {
    let least = old.len().min(new.len());
    let head = (0..least).take_while(|&n| old[n] == new[n]).count();
    let tail = old.iter().rev().zip(new.iter().rev());
    let tail = tail.take_while(|(a, b)| a == b).count().min(least - head);
    let (old, new) = (old.len(), new.len());
    move |l| match l {
        _ if l < head => Some(l),
        _ if l >= old - tail => Some(l + new - old),
        _ => None,
    }
}

/// Make `changes` in `lines`; those that overlap share the text between
/// them. Gives each one's cursor its new place.
pub(super) fn apply(
    lines: &mut Vec<String>,
    mut changes: Vec<Change>,
) -> (Moved, Vec<(usize, Pos)>) {
    changes.sort_by_key(|c| (c.from, c.to));
    for i in 1..changes.len() {
        let before = changes[i - 1].to;
        let c = &mut changes[i];
        c.from = c.from.max(before);
        c.to = c.to.max(c.from);
    }
    let mut moved = Moved { done: Vec::new() };
    let mut places = Vec::new();
    for c in &changes {
        // From the end of the one before it, touching or not.
        let from = match moved.done.last() {
            Some((_, to, end)) if c.from.0 == to.0 => (end.0, end.1 + c.from.1 - to.1),
            Some((_, to, end)) => (c.from.0 + end.0 - to.0, c.from.1),
            None => c.from,
        };
        let end = end_of(from, &c.text);
        moved.done.push((c.from, c.to, end));
        places.push((c.cursor, end));
    }
    for c in changes.iter().rev() {
        let head = &lines[c.from.0][..byte_at(&lines[c.from.0], c.from.1)];
        let tail = &lines[c.to.0][byte_at(&lines[c.to.0], c.to.1)..];
        let new = format!("{head}{}{tail}", c.text);
        lines.splice(c.from.0..=c.to.0, new.split('\n').map(str::to_string));
    }
    (moved, places)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word around `col`, or the one that ends there.
pub(super) fn word_at(line: &str, col: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let col = col.min(chars.len());
    let from = col
        - chars[..col]
            .iter()
            .rev()
            .take_while(|c| is_word(**c))
            .count();
    let to = col + chars[col..].iter().take_while(|c| is_word(**c)).count();
    (from < to).then_some((from, to))
}

/// Where the word before `col` starts: spaces, then a word or a run of
/// signs.
pub(super) fn word_left(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().take(col).collect();
    let mut i = chars.len();
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    if i > 0 {
        let word = is_word(chars[i - 1]);
        while i > 0 && !chars[i - 1].is_whitespace() && is_word(chars[i - 1]) == word {
            i -= 1;
        }
    }
    i
}

/// Where the word after `col` ends.
pub(super) fn word_right(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut i = col.min(chars.len());
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if i < chars.len() {
        let word = is_word(chars[i]);
        while i < chars.len() && !chars[i].is_whitespace() && is_word(chars[i]) == word {
            i += 1;
        }
    }
    i
}

/// Every place of `needle` in `lines`, in order, none over another; with
/// `whole`, only where it is a word of its own.
pub(super) fn places(lines: &[String], needle: &str, whole: bool) -> Vec<(Pos, Pos)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let text = lines.join("\n");
    let (mut out, mut line, mut start, mut from) = (Vec::new(), 0, 0, 0);
    while let Some(at) = text[from..].find(needle).map(|at| at + from) {
        let end = at + needle.len();
        from = end;
        let beside = text[..at].chars().next_back().is_some_and(is_word)
            || text[end..].chars().next().is_some_and(is_word);
        if whole && beside {
            continue;
        }
        // Count on from the last one: the text is read once.
        while let Some(n) = text[start..at].find('\n') {
            start += n + 1;
            line += 1;
        }
        let a = (line, char_len(&text[start..at]));
        out.push((a, end_of(a, needle)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(str::to_string).collect()
    }

    fn change(cursor: usize, from: Pos, to: Pos, text: &str) -> Change {
        Change {
            cursor,
            from,
            to,
            text: text.into(),
        }
    }

    #[test]
    fn changes_are_made_together() {
        let mut l = lines("abc\ndef\nghi");
        let (moved, at) = apply(
            &mut l,
            vec![
                change(1, (1, 1), (1, 2), "X"),
                change(0, (0, 1), (0, 1), "1\n2"),
                change(2, (1, 3), (2, 1), ""),
            ],
        );
        assert_eq!(l.join("|"), "a1|2bc|dXfhi");
        assert_eq!(at, [(0, (1, 1)), (1, (2, 2)), (2, (2, 3))]);
        assert_eq!(moved.now((0, 2)), (1, 2));
        assert_eq!(moved.now((2, 2)), (2, 4));
        assert_eq!((moved.line(1), moved.line(2)), (Some(2), None));
    }

    #[test]
    fn changes_that_overlap_take_each_letter_once() {
        let mut l = lines("aé cd");
        let (_, at) = apply(
            &mut l,
            vec![
                change(0, (0, 0), (0, 3), "-"),
                change(1, (0, 1), (0, 4), "+"),
            ],
        );
        assert_eq!(l, ["-+d"]);
        assert_eq!(at, [(0, (0, 1)), (1, (0, 2))]);
    }

    #[test]
    fn words_and_places() {
        let l = "self.speed = old_speed";
        assert_eq!(word_at(l, 7), Some((5, 10)));
        assert_eq!(word_at(l, 4), Some((0, 4)));
        assert_eq!(word_at("a  b", 2), None);
        assert_eq!((word_left(l, 10), word_right(l, 4)), (5, 5));
        let t = lines("speed\nold_speed speed\né speed");
        let whole: Vec<Pos> = places(&t, "speed", true).iter().map(|p| p.0).collect();
        assert_eq!(whole, [(0, 0), (1, 10), (2, 2)]);
        assert_eq!(places(&t, "speed", false).len(), 4);
        assert_eq!(places(&t, "speed\né", false), [((1, 10), (2, 1))]);
        assert_eq!(slice(&t, (0, 3), (2, 1)), "ed\nold_speed speed\né");
    }
}
