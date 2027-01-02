//! What can be folded in a Luau text (ADR-164): functions, blocks,
//! tables, long strings and long comments that span lines.

/// The lines a fold hides: everything between its first line and its last
/// (`end`, `}`), which both stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Region {
    pub first: usize,
    pub last: usize,
}

impl Region {
    pub fn hides(&self, line: usize) -> bool {
        line > self.first && line < self.last
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// Closed by `end`.
    Block,
    /// Closed by `until`.
    Repeat,
    Brace,
}

struct Scan {
    regions: Vec<Region>,
    /// What is open: its kind, its line, and the `if` expressions that
    /// wait for their `else` around it.
    open: Vec<(Open, usize, usize)>,
    /// `if` expressions (`x = if a then b else c`), which have no `end`.
    asking: usize,
    /// The last word or sign lets an expression follow, so an `if` there
    /// is one.
    wants_value: bool,
}

impl Scan {
    fn open(&mut self, what: Open, line: usize) {
        self.open.push((what, line, self.asking));
        self.asking = 0;
    }

    /// Close the nearest `what`, and with it what was left open inside.
    fn close(&mut self, what: Open, line: usize) {
        if let Some(at) = self.open.iter().rposition(|o| o.0 == what) {
            let (_, first, asking) = self.open[at];
            self.open.truncate(at);
            self.asking = asking;
            self.add(first, line);
        }
    }

    fn add(&mut self, first: usize, last: usize) {
        if last > first + 1 {
            self.regions.push(Region { first, last });
        }
    }

    fn word(&mut self, word: &str, line: usize) {
        let mut wants_value = matches!(word, "return" | "and" | "or" | "not" | "in");
        match word {
            "if" if self.wants_value => {
                self.asking += 1;
                wants_value = true;
            }
            "if" => {
                self.open(Open::Block, line);
                wants_value = true;
            }
            "function" | "do" => self.open(Open::Block, line),
            "repeat" => self.open(Open::Repeat, line),
            "end" => self.close(Open::Block, line),
            "until" => {
                self.close(Open::Repeat, line);
                wants_value = true;
            }
            "elseif" | "while" => wants_value = true,
            "then" => wants_value = self.asking > 0,
            "else" if self.asking > 0 => {
                self.asking -= 1;
                wants_value = true;
            }
            _ => {}
        }
        self.wants_value = wants_value;
    }
}

/// The level of a long bracket (`[[`, `[==[`) at the start of `s`.
fn long_bracket(s: &str) -> Option<usize> {
    let rest = s.strip_prefix('[')?;
    let level = rest.bytes().take_while(|b| *b == b'=').count();
    rest[level..].starts_with('[').then_some(level)
}

/// Every stretch of `lines` that can be folded, by first line; of those
/// that start on one line, only the longest.
pub(super) fn regions(lines: &[String]) -> Vec<Region> {
    let mut s = Scan {
        regions: Vec::new(),
        open: Vec::new(),
        asking: 0,
        wants_value: false,
    };
    // A long string or comment left open: how it ends, and its line.
    let mut long: Option<(String, usize)> = None;
    for (l, line) in lines.iter().enumerate() {
        let mut i = 0;
        while i < line.len() {
            let rest = &line[i..];
            if let Some((end, first)) = &long {
                let Some(at) = rest.find(end.as_str()) else {
                    break;
                };
                i += at + end.len();
                s.add(*first, l);
                long = None;
                s.wants_value = false;
                continue;
            }
            let comment = rest.strip_prefix("--");
            if let Some(level) = long_bracket(comment.unwrap_or(rest)) {
                long = Some((format!("]{}]", "=".repeat(level)), l));
                i += level + 2 + if comment.is_some() { 2 } else { 0 };
                continue;
            }
            if comment.is_some() {
                break;
            }
            let c = rest.chars().next().unwrap_or(' ');
            if matches!(c, '"' | '\'' | '`') {
                let mut escaped = false;
                let end = rest[1..].find(|x| {
                    let ends = x == c && !escaped;
                    escaped = x == '\\' && !escaped;
                    ends
                });
                i = end.map_or(line.len(), |at| i + at + 2);
                s.wants_value = false;
                continue;
            }
            if c.is_ascii_alphabetic() || c == '_' {
                let end = rest
                    .find(|x: char| !(x.is_ascii_alphanumeric() || x == '_'))
                    .unwrap_or(rest.len());
                // `t.end` and `self:repeat` are names.
                let named = line[..i].ends_with(['.', ':']) && !line[..i].ends_with("..");
                if named {
                    s.wants_value = false;
                } else {
                    s.word(&rest[..end], l);
                }
                i += end;
                continue;
            }
            match c {
                '{' => {
                    s.open(Open::Brace, l);
                    s.wants_value = true;
                }
                '}' => {
                    s.close(Open::Brace, l);
                    s.wants_value = false;
                }
                _ if c.is_whitespace() => {}
                // `number?` and `Array<number>` end a type.
                ')' | ']' | ';' | '?' | '>' => s.wants_value = false,
                // `..` joins; `...` is a value.
                '.' => {
                    let before = &line[..=i];
                    s.wants_value = before.ends_with("..") && !before.ends_with("...");
                }
                _ => s.wants_value = !c.is_ascii_digit(),
            }
            i += c.len_utf8();
        }
    }
    let mut found = s.regions;
    found.sort_by_key(|r| (r.first, std::cmp::Reverse(r.last)));
    found.dedup_by_key(|r| r.first);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(usize, usize)> {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        regions(&lines)
            .into_iter()
            .map(|r| (r.first, r.last))
            .collect()
    }

    #[test]
    fn functions_blocks_and_tables() {
        let text = "local t = {\n  a = 1,\n}\nfunction f(x)\n  if x then\n    g()\n  end\nend";
        assert_eq!(found(text), [(0, 2), (3, 7), (4, 6)]);
        let text = "for i = 1, 3 do\n  while a do\n    b()\n  end\nend\nrepeat\n  c()\nuntil d";
        assert_eq!(found(text), [(0, 4), (1, 3), (5, 7)]);
        assert_eq!(found("if a then\nend"), [], "nothing between");
    }

    #[test]
    fn an_if_expression_has_no_end() {
        let text = "function f(a)\n  local x = if a then 1 else 2\n  return if a then x else if x then 3 else 4\nend";
        assert_eq!(found(text), [(0, 3)]);
        let text = "function f(a)\n  g(if a then function()\n    b()\n  end else nil)\n  c()\nend";
        assert_eq!(found(text), [(0, 5), (1, 3)]);
        let text = "if a then\n  if b then\n    c()\n  else\n    d()\n  end\nend";
        assert_eq!(found(text), [(0, 6), (1, 5)]);
    }

    #[test]
    fn words_in_strings_comments_and_names_open_nothing() {
        let text = "function f()\n  local s = \"do\" .. 'if' -- function\n  t.repeat_ = t.end\n  x = `do {s}`\nend";
        assert_eq!(found(text), [(0, 4)]);
        let text = "--[[ one\nfunction\ntwo ]]\nlocal s = [==[\n do ]]\n]==]\nf()";
        assert_eq!(found(text), [(0, 2), (3, 5)]);
    }

    #[test]
    fn a_text_being_typed_folds_what_it_can() {
        // `f` has no `end` yet; a stray `}` closes nothing.
        assert_eq!(
            found("function f()\n  if a then\n    b()\n  end\n}"),
            [(1, 3)]
        );
        assert_eq!(found("end\nend\nlocal a"), []);
    }

    #[test]
    fn an_if_after_a_type_or_the_varargs_is_a_block() {
        for first in [
            "function f(...)\n  local a = ...",
            "function f(a): number?\n  g()",
            "function f(a)\n  local b: number?",
            "function f(a)\n  local b: Array<number>",
        ] {
            let text = format!("{first}\n  if a then\n    g()\n  end\n  h()\nend");
            assert_eq!(found(&text), [(0, 6), (2, 4)], "{first}");
        }
        assert_eq!(
            found("function f(): number?\n  if a then\n    g()\n  end\nend"),
            [(0, 4), (1, 3)]
        );
        let text = "function f(a)\n  g(\"a\" .. if a then 1 else 2)\n  h()\nend";
        assert_eq!(found(text), [(0, 3)]);
    }
}
