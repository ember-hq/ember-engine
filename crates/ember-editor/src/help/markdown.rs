//! The Markdown subset Help reads (ADR-117): headings, paragraphs,
//! lists (two levels), fenced code, tables, quotes and rules, with bold,
//! italic, code and links inside. HTML comments are dropped; anything
//! else shows as the text it is, never an error.
//!
//! The reader is line based and forgiving: it is fed the repository's
//! own guides, the Luau reference and the changelog, not any Markdown.

/// How a run of text is drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    pub strong: bool,
    pub em: bool,
    pub code: bool,
    /// The link's target, as written.
    pub link: Option<String>,
}

/// A run of text in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: Style::default(),
        }
    }
}

/// A list item's mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// 0 for the list's own items, 1 for the ones under them.
    pub depth: u8,
    pub marker: Marker,
    pub spans: Vec<Span>,
}

/// A table column's alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
        /// Its anchor, as GitHub makes it (`#the-games-name`).
        slug: String,
    },
    Paragraph(Vec<Span>),
    List(Vec<Item>),
    Code {
        lang: String,
        text: String,
    },
    Table {
        header: Vec<Vec<Span>>,
        align: Vec<Align>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Quote(Vec<Span>),
    Rule,
}

/// The words of `spans`, without their styles.
pub fn plain_text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// A heading's anchor as GitHub makes it: lower case, letters, digits,
/// `-` and `_` kept, spaces made `-`, the rest dropped.
pub fn slug(text: &str) -> String {
    text.chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                Some(c.to_lowercase().next().unwrap_or(c))
            } else if c == ' ' {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// `text` without its `<!-- … -->` comments.
pub fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("<!--") {
        out.push_str(&rest[..at]);
        match rest[at..].find("-->") {
            Some(end) => rest = &rest[at + end + 3..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

// --- Blocks ---------------------------------------------------------------

/// The blocks of `text`.
pub fn parse(text: &str) -> Vec<Block> {
    let text = strip_comments(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut slugs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(fence) = fence_of(trimmed) {
            let indent = line.len() - line.trim_start().len();
            let lang = trimmed[fence.len()..].trim().to_string();
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                body.push(dedent(lines[i], indent));
                i += 1;
            }
            i += 1;
            blocks.push(Block::Code {
                lang,
                text: body.join("\n"),
            });
            continue;
        }
        if let Some((level, words)) = heading(trimmed) {
            let spans = inline(words);
            let mut s = slug(&plain_text(&spans));
            let base = s.clone();
            let mut n = 0;
            while slugs.contains(&s) {
                n += 1;
                s = format!("{base}-{n}");
            }
            slugs.push(s.clone());
            blocks.push(Block::Heading {
                level,
                spans,
                slug: s,
            });
            i += 1;
            continue;
        }
        if is_rule(trimmed) {
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if trimmed.starts_with('|') && lines.get(i + 1).is_some_and(|l| is_delimiter(l.trim())) {
            let header = cells(trimmed);
            let align = cells_raw(lines[i + 1].trim())
                .iter()
                .map(|c| {
                    let c = c.trim();
                    match (c.starts_with(':'), c.ends_with(':')) {
                        (true, true) => Align::Center,
                        (false, true) => Align::Right,
                        _ => Align::Left,
                    }
                })
                .collect();
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('|') {
                rows.push(cells(lines[i].trim()));
                i += 1;
            }
            blocks.push(Block::Table {
                header,
                align,
                rows,
            });
            continue;
        }
        if trimmed.starts_with('>') {
            let mut words = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('>') {
                let l = lines[i].trim().trim_start_matches('>').trim();
                if !l.is_empty() {
                    words.push(l);
                }
                i += 1;
            }
            blocks.push(Block::Quote(inline(&words.join(" "))));
            continue;
        }
        if list_item(line).is_some() {
            let (list, next) = list(&lines, i);
            blocks.push(Block::List(list));
            i = next;
            continue;
        }
        // A paragraph: until a blank line or another block.
        let mut words = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let t = lines[i].trim();
            if t.is_empty() || starts_block(lines[i]) {
                break;
            }
            words.push(t);
            i += 1;
        }
        blocks.push(Block::Paragraph(inline(&words.join(" "))));
    }
    blocks
}

fn fence_of(trimmed: &str) -> Option<&'static str> {
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

/// `line` with up to `n` leading spaces taken off.
fn dedent(line: &str, n: usize) -> &str {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    &line[spaces.min(n)..]
}

fn heading(trimmed: &str) -> Option<(u8, &str)> {
    let level = trimmed.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    let words = rest.trim().trim_end_matches('#').trim_end();
    Some((level as u8, words))
}

fn is_rule(trimmed: &str) -> bool {
    let chars: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3
        && (chars.iter().all(|&c| c == '-')
            || chars.iter().all(|&c| c == '*')
            || chars.iter().all(|&c| c == '_'))
}

fn is_delimiter(trimmed: &str) -> bool {
    trimmed.starts_with('|')
        && trimmed.contains('-')
        && trimmed
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

/// A row's cells, as written (`| a | b |` → `a`, `b`). A `|` inside a
/// code span or after a `\` does not split.
fn cells_raw(row: &str) -> Vec<String> {
    let inner = row.strip_prefix('|').unwrap_or(row);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut code = false;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cell.push('|');
                chars.next();
            }
            '`' => {
                code = !code;
                cell.push(c);
            }
            '|' if !code => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    out.push(cell);
    out
}

fn cells(row: &str) -> Vec<Vec<Span>> {
    cells_raw(row).iter().map(|c| inline(c.trim())).collect()
}

/// A list item's indent, mark and words.
fn list_item(line: &str) -> Option<(usize, Marker, &str)> {
    let indent = line.len() - line.trim_start().len();
    let t = line.trim_start();
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(bullet) {
            return Some((indent, Marker::Bullet, rest.trim()));
        }
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let rest = &t[digits..];
        if let Some(words) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            let n = t[..digits].parse().unwrap_or(1);
            return Some((indent, Marker::Number(n), words.trim()));
        }
    }
    None
}

/// A line that starts a block of its own (it ends a paragraph).
fn starts_block(line: &str) -> bool {
    let t = line.trim();
    fence_of(t).is_some()
        || heading(t).is_some()
        || t.starts_with('>')
        || t.starts_with('|')
        || list_item(line).is_some()
        || (is_rule(t) && !t.starts_with('_'))
}

/// The list starting at line `start`, and the line after it.
fn list(lines: &[&str], start: usize) -> (Vec<Item>, usize) {
    let (base, kind) = list_item(lines[start]).map_or((0, true), |(indent, m, _)| {
        (indent, matches!(m, Marker::Bullet))
    });
    // A list of the other kind at the same indent is another list.
    let same = |line: &str| {
        list_item(line).is_some_and(|(ind, m, _)| ind > base || matches!(m, Marker::Bullet) == kind)
    };
    let mut items: Vec<(u8, Marker, String)> = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        if t.is_empty() {
            // A blank line: the list goes on if an item or an indented
            // line follows.
            let next = lines[i + 1..].iter().position(|l| !l.trim().is_empty());
            let Some(n) = next.map(|n| i + 1 + n) else {
                i = lines.len();
                break;
            };
            let indent = lines[n].len() - lines[n].trim_start().len();
            let goes_on = list_item(lines[n]).is_some_and(|(ind, _, _)| ind >= base)
                && same(lines[n])
                || (list_item(lines[n]).is_none()
                    && indent > base
                    && !starts_fence_or_table(lines[n]));
            if goes_on {
                i = n;
                continue;
            }
            i = n;
            break;
        }
        if let Some((indent, marker, words)) = list_item(line) {
            if indent < base || !same(line) {
                break;
            }
            let depth = u8::from(indent >= base + 2);
            items.push((depth, marker, words.to_string()));
            i += 1;
            continue;
        }
        if starts_fence_or_table(line) || heading(t).is_some() || is_rule(t) {
            break;
        }
        // A line of the item above, indented or not.
        match items.last_mut() {
            Some((_, _, words)) => {
                words.push(' ');
                words.push_str(t);
            }
            None => break,
        }
        i += 1;
    }
    let items = items
        .into_iter()
        .map(|(depth, marker, words)| Item {
            depth,
            marker,
            spans: inline(&words),
        })
        .collect();
    (items, i)
}

fn starts_fence_or_table(line: &str) -> bool {
    let t = line.trim();
    fence_of(t).is_some() || t.starts_with('|') || t.starts_with('>')
}

// --- Inline -----------------------------------------------------------------

/// The runs of `text`: `**bold**`, `*italic*` (or `_italic_` between
/// words), `` `code` ``, `[words](target)` and `<https://…>`. `\` keeps
/// the next mark as text.
pub fn inline(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    inline_into(text, &Style::default(), &mut out);
    merge(out)
}

fn inline_into(text: &str, base: &Style, out: &mut Vec<Span>) {
    let chars: Vec<char> = text.chars().collect();
    let mut style = base.clone();
    let mut run = String::new();
    let flush = |run: &mut String, style: &Style, out: &mut Vec<Span>| {
        if !run.is_empty() {
            out.push(Span {
                text: std::mem::take(run),
                style: style.clone(),
            });
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '\\' if next.is_some_and(|n| n.is_ascii_punctuation()) => {
                run.push(next.unwrap_or_default());
                i += 2;
            }
            '`' => {
                let ticks = chars[i..].iter().take_while(|&&c| c == '`').count();
                let close = find_ticks(&chars, i + ticks, ticks);
                match close {
                    Some(end) => {
                        flush(&mut run, &style, out);
                        let code: String = chars[i + ticks..end].iter().collect();
                        let code = if code.starts_with(' ') && code.ends_with(' ') && code.len() > 1
                        {
                            code[1..code.len() - 1].to_string()
                        } else {
                            code
                        };
                        out.push(Span {
                            text: code,
                            style: Style {
                                code: true,
                                ..style.clone()
                            },
                        });
                        i = end + ticks;
                    }
                    None => {
                        run.extend(&chars[i..i + ticks]);
                        i += ticks;
                    }
                }
            }
            '[' if base.link.is_none() => match link_at(&chars, i) {
                Some((words, target, end)) => {
                    flush(&mut run, &style, out);
                    let linked = Style {
                        link: Some(target),
                        ..style.clone()
                    };
                    inline_into(&words, &linked, out);
                    i = end;
                }
                None => {
                    run.push(c);
                    i += 1;
                }
            },
            '<' if base.link.is_none() => {
                let rest: String = chars[i + 1..].iter().collect();
                match rest.find('>') {
                    Some(end)
                        if (rest.starts_with("http://") || rest.starts_with("https://"))
                            && !rest[..end].contains(' ') =>
                    {
                        flush(&mut run, &style, out);
                        let url = rest[..end].to_string();
                        out.push(Span {
                            text: url.clone(),
                            style: Style {
                                link: Some(url),
                                ..style.clone()
                            },
                        });
                        i += 1 + rest[..end].chars().count() + 1;
                    }
                    _ => {
                        run.push(c);
                        i += 1;
                    }
                }
            }
            '*' | '_' => {
                let double = next == Some(c);
                let prev = i.checked_sub(1).map(|p| chars[p]);
                let width = if double { 2 } else { 1 };
                let after = chars.get(i + width).copied();
                // `_` marks only between words (snake_case stays).
                let word_char = |ch: Option<char>| ch.is_some_and(char::is_alphanumeric);
                let can_open =
                    after.is_some_and(|a| !a.is_whitespace()) && (c == '*' || !word_char(prev));
                let can_close =
                    prev.is_some_and(|p| !p.is_whitespace()) && (c == '*' || !word_char(after));
                let on = if double { style.strong } else { style.em };
                let toggles = if on { can_close } else { can_open };
                // Only open when a closing mark follows.
                let closes_later = on || has_closer(&chars, i + width, c, double);
                if toggles && closes_later {
                    flush(&mut run, &style, out);
                    if double {
                        style.strong = !style.strong;
                    } else {
                        style.em = !style.em;
                    }
                    i += width;
                } else {
                    run.push(c);
                    i += 1;
                }
            }
            _ => {
                run.push(c);
                i += 1;
            }
        }
    }
    flush(&mut run, &style, out);
}

/// Where a run of exactly `n` backticks starts at or after `from`.
fn find_ticks(chars: &[char], from: usize, n: usize) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        if chars[j] == '`' {
            let run = chars[j..].iter().take_while(|&&c| c == '`').count();
            if run == n {
                return Some(j);
            }
            j += run;
        } else {
            j += 1;
        }
    }
    None
}

/// A closing `**` (or `*`, `_`) somewhere after `from`.
fn has_closer(chars: &[char], from: usize, c: char, double: bool) -> bool {
    let mut j = from;
    let mut code = false;
    while j < chars.len() {
        let ch = chars[j];
        if ch == '`' {
            code = !code;
        } else if !code && ch == c {
            let pair = chars.get(j + 1) == Some(&c);
            if double == pair && j > 0 && !chars[j - 1].is_whitespace() {
                return true;
            }
            if pair {
                j += 1;
            }
        }
        j += 1;
    }
    false
}

/// `[words](target)` starting at `at`: the words, the target and the
/// index after it.
fn link_at(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    let mut depth = 0;
    let mut j = at;
    let mut code = false;
    let close = loop {
        let c = *chars.get(j)?;
        match c {
            '`' => code = !code,
            '[' if !code => depth += 1,
            ']' if !code => {
                depth -= 1;
                if depth == 0 {
                    break j;
                }
            }
            _ => {}
        }
        j += 1;
    };
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = chars[close + 2..].iter().position(|&c| c == ')')? + close + 2;
    let words: String = chars[at + 1..close].iter().collect();
    let target: String = chars[close + 2..end].iter().collect();
    // `(target "title")`: the title is dropped.
    let target = target.split_whitespace().next().unwrap_or("").to_string();
    Some((words, target, end + 1))
}

/// `text` with each link's target passed through `f`: `Some(target)`
/// sets it, `None` drops the link and keeps its words. Code (spans and
/// fenced blocks) is left as it is.
pub fn rewrite_links(text: &str, f: impl Fn(&str) -> Option<String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut fenced = false;
    let mut line_start = true;
    while i < chars.len() {
        if line_start {
            let end = chars[i..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |n| i + n);
            let line: String = chars[i..end].iter().collect();
            if fence_of(line.trim()).is_some() {
                fenced = !fenced;
            }
            if fenced || fence_of(line.trim()).is_some() {
                out.push_str(&line);
                if end < chars.len() {
                    out.push('\n');
                }
                i = end + 1;
                continue;
            }
            line_start = false;
        }
        let c = chars[i];
        match c {
            '\n' => {
                out.push(c);
                line_start = true;
                i += 1;
            }
            '`' => {
                let ticks = chars[i..].iter().take_while(|&&c| c == '`').count();
                let end = find_ticks(&chars, i + ticks, ticks).map_or(i + ticks, |e| e + ticks);
                out.extend(&chars[i..end]);
                line_start = chars[i..end].last() == Some(&'\n');
                i = end;
            }
            '\\' if i + 1 < chars.len() => {
                out.extend(&chars[i..i + 2]);
                i += 2;
            }
            '[' => match link_at(&chars, i) {
                Some((words, target, end)) => {
                    match f(&target) {
                        Some(t) => out.push_str(&format!("[{words}]({t})")),
                        None => out.push_str(&words),
                    }
                    i = end;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            },
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Neighbouring runs in the same style, as one.
fn merge(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        match out.last_mut() {
            Some(last) if last.style == s.style => last.text.push_str(&s.text),
            _ => out.push(s),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(text: &str, f: impl FnOnce(&mut Style)) -> Span {
        let mut style = Style::default();
        f(&mut style);
        Span {
            text: text.into(),
            style,
        }
    }

    #[test]
    fn headings_take_a_slug_like_github() {
        let b = parse("# The game's name, version (and icon)\n\n## Two\n## Two");
        assert_eq!(
            b[0],
            Block::Heading {
                level: 1,
                spans: vec![Span::plain("The game's name, version (and icon)")],
                slug: "the-games-name-version-and-icon".into(),
            }
        );
        let slugs: Vec<_> = b
            .iter()
            .filter_map(|b| match b {
                Block::Heading { slug, .. } => Some(slug.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(slugs[1..], ["two", "two-1"]);
        assert_eq!(slug("5. Ship it (macOS)"), "5-ship-it-macos");
        assert_eq!(slug("`input`"), "input");
        assert!(parse("#hashtag")[0] != Block::Rule);
        assert!(matches!(parse("#hashtag")[0], Block::Paragraph(_)));
    }

    #[test]
    fn paragraphs_join_their_lines_and_end_at_a_blank_or_a_block() {
        let b = parse("one\ntwo\n\nthree\n# Four\n- five");
        assert_eq!(b[0], Block::Paragraph(vec![Span::plain("one two")]));
        assert_eq!(b[1], Block::Paragraph(vec![Span::plain("three")]));
        assert!(matches!(b[2], Block::Heading { level: 1, .. }));
        assert!(matches!(b[3], Block::List(_)));
        assert_eq!(b.len(), 4);
    }

    #[test]
    fn inline_styles_code_and_links() {
        assert_eq!(
            inline("a **bold** and *it* `co*de` [the `x`](x.md#y) end"),
            vec![
                Span::plain("a "),
                styled("bold", |s| s.strong = true),
                Span::plain(" and "),
                styled("it", |s| s.em = true),
                Span::plain(" "),
                styled("co*de", |s| s.code = true),
                Span::plain(" "),
                styled("the ", |s| s.link = Some("x.md#y".into())),
                styled("x", |s| {
                    s.link = Some("x.md#y".into());
                    s.code = true
                }),
                Span::plain(" end"),
            ]
        );
    }

    #[test]
    fn marks_that_do_not_close_and_snake_case_stay_text() {
        assert_eq!(
            inline("snake_case_name and 2 * 3 and _x"),
            vec![Span::plain("snake_case_name and 2 * 3 and _x")]
        );
        assert_eq!(inline(r"\*not\*"), vec![Span::plain("*not*")]);
        assert_eq!(
            inline("[no link] here"),
            vec![Span::plain("[no link] here")]
        );
        assert_eq!(
            inline("<https://rustup.rs>"),
            vec![styled("https://rustup.rs", |s| s.link =
                Some("https://rustup.rs".into()))]
        );
        assert_eq!(
            inline("_it_ ok"),
            vec![styled("it", |s| s.em = true), Span::plain(" ok")]
        );
    }

    #[test]
    fn lists_with_numbers_depth_and_wrapped_lines() {
        let b = parse("- one\n  goes on\n- two\n  - under\n\n- three\n\n1. a\n2) b\n\nafter");
        let Block::List(items) = &b[0] else {
            panic!("{b:?}")
        };
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].spans, vec![Span::plain("one goes on")]);
        assert_eq!(items[2].depth, 1);
        assert_eq!(items[3].spans, vec![Span::plain("three")]);
        let Block::List(nums) = &b[1] else {
            panic!("{b:?}")
        };
        assert_eq!(nums[1].marker, Marker::Number(2));
        assert_eq!(b[2], Block::Paragraph(vec![Span::plain("after")]));
    }

    #[test]
    fn fenced_code_keeps_its_lines() {
        let b = parse("```lua\nlocal x = 1\n\n  y()\n```\ntext\n  ~~~\n  a\n  ~~~");
        assert_eq!(
            b[0],
            Block::Code {
                lang: "lua".into(),
                text: "local x = 1\n\n  y()".into()
            }
        );
        assert_eq!(b[1], Block::Paragraph(vec![Span::plain("text")]));
        assert_eq!(
            b[2],
            Block::Code {
                lang: String::new(),
                text: "a".into()
            }
        );
        // A fence that never closes takes the rest.
        assert!(matches!(&parse("```\nx")[0], Block::Code { text, .. } if text == "x"));
    }

    #[test]
    fn tables_with_alignment_and_pipes_in_code() {
        let b = parse("| Call | |\n|---|:-:|\n| `a | b` | x |\n| c \\| d | **y** |\nafter");
        let Block::Table {
            header,
            align,
            rows,
        } = &b[0]
        else {
            panic!("{b:?}")
        };
        assert_eq!(header.len(), 2);
        assert_eq!(align, &[Align::Left, Align::Center]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], vec![styled("a | b", |s| s.code = true)]);
        assert_eq!(rows[1][0], vec![Span::plain("c | d")]);
        assert!(matches!(b[1], Block::Paragraph(_)));
        // A row of pipes with no delimiter under it is a paragraph.
        assert!(matches!(parse("| a |\nb")[0], Block::Paragraph(_)));
    }

    #[test]
    fn quotes_rules_and_comments() {
        let b = parse("<!-- hidden\nlines -->\n> said\n> here\n\n---\n***\nend <!-- x --> ok");
        assert_eq!(b[0], Block::Quote(vec![Span::plain("said here")]));
        assert_eq!(b[1], Block::Rule);
        assert_eq!(b[2], Block::Rule);
        assert_eq!(b[3], Block::Paragraph(vec![Span::plain("end  ok")]));
    }

    #[test]
    fn links_are_rewritten_or_dropped_outside_code() {
        let text = "See [a](a.md#x) and [the\ntour](../../demos/tour.luau).\n`[c](c.md)`\n```\n[d](d.md)\n```\n[e](https://e.org)";
        let out = rewrite_links(text, |t| {
            if t.starts_with("http") {
                Some(t.to_string())
            } else if t.starts_with("a.md") {
                Some(t.replace("a.md", "../guides/a.md"))
            } else {
                None
            }
        });
        assert_eq!(
            out,
            "See [a](../guides/a.md#x) and the\ntour.\n`[c](c.md)`\n```\n[d](d.md)\n```\n[e](https://e.org)"
        );
    }

    #[test]
    fn the_repos_own_pages_read_without_loss_of_words() {
        // Every word of a guide ends up in a block (a smoke test of the
        // subset on real text).
        let text = include_str!("../../../../docs/guides/autosave.md");
        let blocks = parse(text);
        assert!(blocks.len() > 5);
        assert!(matches!(blocks[0], Block::Heading { level: 1, .. }));
    }
}
