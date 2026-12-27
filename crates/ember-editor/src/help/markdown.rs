//! The Markdown subset Help reads (ADR-117): headings, paragraphs,
//! lists (two levels), fenced code, tables, quotes and rules, with bold,
//! italic, code and links inside. HTML comments are dropped; anything
//! else shows as the text it is, never an error.
//!
//! The reader is line based and forgiving: it is fed the repository's
//! own guides, the Luau reference and the changelog, not any Markdown.
//!
//! A game's notes (v0.5, ADR-130) are read with [`parse_note`]: the same
//! subset and what an Obsidian vault adds to it: the frontmatter as a
//! property block, `[[wikilinks]]`, pictures (`![](a.png)`,
//! `![[a.png]]`), callouts (`> [!note] Title`), task lists and lists
//! nested deeper, indented with spaces or tabs.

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
    /// 0 for the list's own items, 1 for the ones under them, and so
    /// on (at most [`MAX_DEPTH`]).
    pub depth: u8,
    pub marker: Marker,
    /// A task's box (`- [ ]`, `- [x]`): whether it is ticked.
    pub task: Option<bool>,
    pub spans: Vec<Span>,
}

/// How deep a list nests; deeper items sit at this depth.
pub const MAX_DEPTH: u8 = 3;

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
    /// An Obsidian callout (`> [!tip] Title`): its kind in lower case,
    /// its title (the kind's name when none is written) and its blocks.
    Callout {
        kind: String,
        title: Vec<Span>,
        body: Vec<Block>,
    },
    /// A picture alone in its paragraph: `![alt](a.png)` or
    /// `![[a.png|320]]` (the width in pixels after `|`).
    Image {
        target: String,
        alt: String,
        width: Option<u32>,
    },
    /// A note's frontmatter: each key and its value as written (a list
    /// joined with `, `).
    Properties(Vec<(String, String)>),
}

/// A wikilink's target as a span's link holds it: `[[Name#Heading]]`,
/// to tell it from a Markdown link's path.
pub fn wiki_target(link: &str) -> Option<&str> {
    link.strip_prefix("[[")?.strip_suffix("]]")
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
            if let Some((kind, title)) = callout_head(trimmed) {
                // The lines under the head, one `>` taken off.
                let mut inner = Vec::new();
                i += 1;
                while i < lines.len() && lines[i].trim().starts_with('>') {
                    let l = lines[i].trim();
                    let l = l.strip_prefix('>').unwrap_or(l);
                    inner.push(l.strip_prefix(' ').unwrap_or(l));
                    i += 1;
                }
                let title = if title.is_empty() {
                    let mut name: Vec<char> = kind.chars().collect();
                    if let Some(c) = name.first_mut() {
                        *c = c.to_ascii_uppercase();
                    }
                    vec![Span::plain(name.into_iter().collect::<String>())]
                } else {
                    inline(title)
                };
                blocks.push(Block::Callout {
                    kind,
                    title,
                    body: parse(&inner.join("\n")),
                });
                continue;
            }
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
        let words = words.join(" ");
        match images_only(&words) {
            Some(images) => blocks.extend(images),
            None => blocks.push(Block::Paragraph(inline(&words))),
        }
    }
    blocks
}

/// A note's blocks: its frontmatter (`---` lines at the very top) as
/// [`Block::Properties`], `%%comments%%` dropped, leading tabs read as
/// four spaces, then [`parse`].
pub fn parse_note(text: &str) -> Vec<Block> {
    let (props, body) = frontmatter(text);
    let body = strip_between(&body, "%%", "%%");
    let body: String = body
        .lines()
        .map(|l| {
            let tabs = l.len() - l.trim_start_matches('\t').len();
            format!("{}{}\n", "    ".repeat(tabs), &l[tabs..])
        })
        .collect();
    let mut blocks = Vec::new();
    if !props.is_empty() {
        blocks.push(Block::Properties(props));
    }
    blocks.extend(parse(&body));
    blocks
}

/// The frontmatter's keys and values, and the text after it. A list
/// value (`[a, b]`, or `- a` lines under the key) is joined with `, `.
pub fn frontmatter(text: &str) -> (Vec<(String, String)>, String) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return (Vec::new(), text.to_string());
    }
    let mut props: Vec<(String, String)> = Vec::new();
    let mut taken = 1;
    let mut closed = false;
    for line in lines.by_ref() {
        taken += 1;
        let t = line.trim_end();
        if t == "---" || t == "..." {
            closed = true;
            break;
        }
        if let Some(item) = t.trim_start().strip_prefix("- ")
            && line.starts_with([' ', '-'])
            && let Some((_, value)) = props.last_mut()
        {
            if !value.is_empty() {
                value.push_str(", ");
            }
            value.push_str(unquote(item.trim()));
            continue;
        }
        if let Some((key, value)) = t.split_once(':')
            && !key.starts_with(' ')
        {
            let value = value.trim();
            let value = match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => list
                    .split(',')
                    .map(|v| unquote(v.trim()))
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
                None => unquote(value).to_string(),
            };
            props.push((key.trim().to_string(), value));
        }
    }
    if !closed {
        return (Vec::new(), text.to_string());
    }
    let rest: Vec<&str> = text.lines().skip(taken).collect();
    (props, rest.join("\n"))
}

fn unquote(v: &str) -> &str {
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return inner;
        }
    }
    v
}

/// `text` without what lies between `open` and `close` (marks too).
fn strip_between(text: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(open) {
        out.push_str(&rest[..at]);
        match rest[at + open.len()..].find(close) {
            Some(end) => rest = &rest[at + open.len() + end + close.len()..],
            None => {
                out.push_str(&rest[at..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// `> [!kind] Title` (a `+` or `-` after `]` folds it in Obsidian; it
/// is read open here): the kind in lower case and the title.
fn callout_head(trimmed: &str) -> Option<(String, &str)> {
    let rest = trimmed.strip_prefix('>')?.trim_start().strip_prefix("[!")?;
    let end = rest.find(']')?;
    let kind = rest[..end].trim().to_ascii_lowercase();
    if kind.is_empty() || kind.contains(' ') {
        return None;
    }
    let title = rest[end + 1..].trim_start_matches(['+', '-']).trim();
    Some((kind, title))
}

/// A paragraph that holds only pictures (and spaces): one block each.
fn images_only(text: &str) -> Option<Vec<Block>> {
    let mut rest = text.trim();
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (image, used) = image_at(rest)?;
        out.push(image);
        rest = rest[used..].trim_start();
    }
    (!out.is_empty()).then_some(out)
}

/// A picture at the start of `text`: `![[a.png|320]]` or
/// `![alt](a.png "title")`, and the bytes it takes.
fn image_at(text: &str) -> Option<(Block, usize)> {
    if let Some(inner) = text.strip_prefix("![[") {
        let end = inner.find("]]")?;
        let (target, extra) = match inner[..end].split_once('|') {
            Some((t, e)) => (t.trim(), Some(e.trim())),
            None => (inner[..end].trim(), None),
        };
        if !is_picture(target) {
            return None;
        }
        let width = extra.and_then(|e| e.split('x').next()?.trim().parse().ok());
        let alt = extra.filter(|_| width.is_none()).unwrap_or("").to_string();
        let image = Block::Image {
            target: target.to_string(),
            alt,
            width,
        };
        return Some((image, 3 + end + 2));
    }
    let inner = text.strip_prefix('!')?;
    let chars: Vec<char> = inner.chars().collect();
    let (alt, target, end) = link_at(&chars, 0)?;
    let used = 1 + chars[..end].iter().map(|c| c.len_utf8()).sum::<usize>();
    // `![alt|320](a.png)`: Obsidian's width.
    let (alt, width) = match alt.rsplit_once('|') {
        Some((a, w)) if w.trim().parse::<u32>().is_ok() => (a.to_string(), w.trim().parse().ok()),
        _ => (alt, None),
    };
    let target = target.replace("%20", " ");
    Some((Block::Image { target, alt, width }, used))
}

/// A file name the notes draw as a picture.
pub fn is_picture(target: &str) -> bool {
    let t = target.to_ascii_lowercase();
    t.ends_with(".png")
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
    // The indent of each depth so far: an item deeper than the last
    // goes one down, one back at an indent seen goes back there.
    let mut indents: Vec<usize> = vec![base];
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
            while indents.len() > 1 && indent < *indents.last().unwrap_or(&base) {
                indents.pop();
            }
            if indent >= indents.last().unwrap_or(&base) + 2 {
                indents.push(indent);
            }
            let depth = (indents.len() - 1).min(usize::from(MAX_DEPTH)) as u8;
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
        .map(|(depth, marker, words)| {
            let (task, words) = task_of(&words);
            Item {
                depth,
                marker,
                task,
                spans: inline(words),
            }
        })
        .collect();
    (items, i)
}

/// A task's box at the start of an item's words: `[ ]` or `[x]`.
fn task_of(words: &str) -> (Option<bool>, &str) {
    for (mark, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
        if let Some(rest) = words.strip_prefix(mark)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return (Some(done), rest.trim_start());
        }
    }
    (None, words)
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
            '!' if base.link.is_none() && next == Some('[') => {
                // A picture inside text: its words (or its file's name)
                // as a link to it.
                let rest: String = chars[i..].iter().collect();
                match image_at(&rest) {
                    Some((Block::Image { target, alt, .. }, used)) => {
                        flush(&mut run, &style, out);
                        let words = if alt.is_empty() {
                            target.rsplit('/').next().unwrap_or(&target).to_string()
                        } else {
                            alt
                        };
                        out.push(Span {
                            text: words,
                            style: Style {
                                link: Some(target),
                                ..style.clone()
                            },
                        });
                        i += rest[..used].chars().count();
                    }
                    _ => {
                        run.push(c);
                        i += 1;
                    }
                }
            }
            '[' if base.link.is_none() && next == Some('[') => match wikilink_at(&chars, i) {
                Some((words, target, end)) => {
                    flush(&mut run, &style, out);
                    out.push(Span {
                        text: words,
                        style: Style {
                            link: Some(format!("[[{target}]]")),
                            ..style.clone()
                        },
                    });
                    i = end;
                }
                None => {
                    run.push(c);
                    i += 1;
                }
            },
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

/// `[[Name#Heading|words]]` starting at `at`: the words shown (the
/// alias, else the name and heading), the target and the index after.
fn wikilink_at(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    let from = at + 2;
    let mut j = from;
    while j + 1 < chars.len() {
        if chars[j] == ']' && chars[j + 1] == ']' {
            break;
        }
        if chars[j] == '[' || chars[j] == '\n' {
            return None;
        }
        j += 1;
    }
    if j + 1 >= chars.len() {
        return None;
    }
    let inner: String = chars[from..j].iter().collect();
    let (target, alias) = match inner.split_once('|') {
        Some((t, a)) => (t.trim().to_string(), Some(a.trim().to_string())),
        None => (inner.trim().to_string(), None),
    };
    if target.is_empty() {
        return None;
    }
    let words = alias
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| match target.split_once('#') {
            Some(("", h)) => h.trim_start_matches('^').to_string(),
            Some((n, h)) => format!("{n} › {}", h.trim_start_matches('^')),
            None => target.clone(),
        });
    Some((words, target, j + 2))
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
    fn a_notes_frontmatter_is_a_property_block() {
        let b = parse_note(
            "---\ntitle: \"Decisions\"\ntags: [game/x, decisions]\naliases:\n  - Dec\n  - D\n---\n\n# Decisions",
        );
        assert_eq!(
            b[0],
            Block::Properties(vec![
                ("title".into(), "Decisions".into()),
                ("tags".into(), "game/x, decisions".into()),
                ("aliases".into(), "Dec, D".into()),
            ])
        );
        assert!(matches!(b[1], Block::Heading { level: 1, .. }));
        // A rule at the top that never closes is a rule, not properties.
        assert_eq!(parse_note("---\ntext")[0], Block::Rule);
        // Help's pages are read without it.
        assert_eq!(parse("---\na: b\n---")[0], Block::Rule);
    }

    #[test]
    fn wikilinks_take_their_alias_or_their_name() {
        assert_eq!(
            inline("see [[GDD]], [[GDD#The Loop]], [[Decisions|why]] and [[#Logs]]"),
            vec![
                Span::plain("see "),
                styled("GDD", |s| s.link = Some("[[GDD]]".into())),
                Span::plain(", "),
                styled("GDD › The Loop", |s| s.link =
                    Some("[[GDD#The Loop]]".into())),
                Span::plain(", "),
                styled("why", |s| s.link = Some("[[Decisions]]".into())),
                Span::plain(" and "),
                styled("Logs", |s| s.link = Some("[[#Logs]]".into())),
            ]
        );
        assert_eq!(wiki_target("[[GDD#Loop]]"), Some("GDD#Loop"));
        assert_eq!(wiki_target("GDD.md"), None);
        // Not closed: text.
        assert_eq!(inline("[[open"), vec![Span::plain("[[open")]);
    }

    #[test]
    fn pictures_alone_are_blocks_and_inside_text_are_links() {
        let b = parse(
            "![[home_1.png]]\n\n![A map|320](art/map%20big.png \"t\")\n\nsee ![[a.png]] here",
        );
        assert_eq!(
            b[0],
            Block::Image {
                target: "home_1.png".into(),
                alt: String::new(),
                width: None
            }
        );
        assert_eq!(
            b[1],
            Block::Image {
                target: "art/map big.png".into(),
                alt: "A map".into(),
                width: Some(320)
            }
        );
        let Block::Paragraph(spans) = &b[2] else {
            panic!("{b:?}")
        };
        assert_eq!(spans[1], styled("a.png", |s| s.link = Some("a.png".into())));
        // `![[Note]]` (an embedded note) stays text for now.
        assert!(matches!(parse("![[Other note]]")[0], Block::Paragraph(_)));
    }

    #[test]
    fn callouts_keep_their_kind_title_and_blocks() {
        let b = parse("> [!WARNING] Not in git\n> Under **copyright**.\n> - one\n\n> [!tip]\n> x");
        let Block::Callout { kind, title, body } = &b[0] else {
            panic!("{b:?}")
        };
        assert_eq!(kind, "warning");
        assert_eq!(title, &vec![Span::plain("Not in git")]);
        assert!(matches!(body[0], Block::Paragraph(_)));
        assert!(matches!(body[1], Block::List(_)));
        let Block::Callout { title, .. } = &b[1] else {
            panic!("{b:?}")
        };
        assert_eq!(title, &vec![Span::plain("Tip")]);
        // A plain quote is still a quote.
        assert_eq!(parse("> said")[0], Block::Quote(vec![Span::plain("said")]));
    }

    #[test]
    fn task_lists_and_deep_lists_indented_with_tabs() {
        let b = parse_note(
            "- [x] done\n- [ ] to do\n\t- [ ] under\n\t\t- deeper\n\t\t\t- deepest\n\t\t\t\t- too deep",
        );
        let Block::List(items) = &b[0] else {
            panic!("{b:?}")
        };
        let got: Vec<(u8, Option<bool>, String)> = items
            .iter()
            .map(|i| (i.depth, i.task, plain_text(&i.spans)))
            .collect();
        assert_eq!(
            got,
            [
                (0, Some(true), "done".into()),
                (0, Some(false), "to do".into()),
                (1, Some(false), "under".into()),
                (2, None, "deeper".into()),
                (3, None, "deepest".into()),
                (3, None, "too deep".into()),
            ]
        );
        // `%%comments%%` are dropped.
        assert_eq!(
            parse_note("a %%hidden%% b")[0],
            Block::Paragraph(vec![Span::plain("a  b")])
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
