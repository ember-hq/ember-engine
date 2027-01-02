//! Help's pages (ADR-117): one bundle of Markdown pages built from the
//! repository, embedded in the editor so it works offline.
//!
//! ```text
//! index                 Help: where to start
//! guides/<name>         every docs/guides/*.md (found by build.rs)
//! nodes/index           the nodes by Add Node group
//! nodes/<Class>         made from the class database (`make classes`)
//! api/index, api/<sec>  crates/ember-script/API.md, one page a section
//! changes/index         CHANGELOG.md's head and its releases
//! changes/<version>     one release (`unreleased` for [Unreleased])
//! ```
//!
//! A page's id is its path in the bundle without `.md`; links between
//! pages are relative Markdown links, rewritten when the bundle is made,
//! so [`Bundle::write`] gives a folder any Markdown tool reads (the
//! website's docs, R2). The editor draws pages with [`layout`].

pub mod game;
pub mod layout;
pub mod markdown;
pub mod nodes;

use ember_core::ClassDB;
use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/guides.rs"));

/// The changelog and the Luau reference, as the repository has them.
pub const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");
pub const LUAU_API: &str = include_str!("../../../ember-script/API.md");

/// The editor's version (the workspace's), as it is shown: Cargo takes no
/// fourth number, so 0.6.4.1 is `0.6.4+1` there.
pub const VERSION: &str = env!("EMBER_SHOWN_VERSION");

/// The parts of Help, in the order the list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Start,
    Guides,
    Api,
    Nodes,
    Changes,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Self::Start,
        Self::Guides,
        Self::Api,
        Self::Nodes,
        Self::Changes,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Guides => "Guides",
            Self::Api => "Luau API",
            Self::Nodes => "Nodes",
            Self::Changes => "Changes",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Guides => "guides",
            Self::Api => "api",
            Self::Nodes => "nodes",
            Self::Changes => "changes",
        }
    }
}

/// One page of Help.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Its path in the bundle, without `.md`: `nodes/Sprite`.
    pub id: String,
    pub title: String,
    /// The line under the title: a node's summary, a page's part.
    pub hint: String,
    pub section: Section,
    pub markdown: String,
    /// The title and text in lower case, for the search.
    words: String,
}

impl Page {
    fn new(id: impl Into<String>, title: impl Into<String>, hint: &str, section: Section) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            hint: hint.to_string(),
            section,
            markdown: String::new(),
            words: String::new(),
        }
    }

    fn with_markdown(mut self, markdown: String) -> Self {
        self.words = format!("{} {}", self.title, markdown).to_lowercase();
        self.markdown = markdown;
        self
    }
}

/// Every page of Help.
#[derive(Debug, Clone, PartialEq)]
pub struct Bundle {
    pub pages: Vec<Page>,
    /// The editor version the What's new page is for.
    pub version: String,
}

/// The folder part of a page id (`nodes/Sprite` → `nodes`).
fn dir_of(id: &str) -> &str {
    id.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `path` with its `.` and `..` resolved; `None` when it climbs above
/// the top.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// `path` joined to the folder `dir`.
fn join(dir: &str, path: &str) -> Option<String> {
    if dir.is_empty() {
        normalize(path)
    } else {
        normalize(&format!("{dir}/{path}"))
    }
}

/// The relative link from page `from` to page `to` (`../guides/a.md`).
pub fn relative(from: &str, to: &str) -> String {
    let from: Vec<&str> = dir_of(from).split('/').filter(|p| !p.is_empty()).collect();
    let to_parts: Vec<&str> = to.split('/').collect();
    let (to_dir, name) = to_parts.split_at(to_parts.len() - 1);
    let common = from.iter().zip(to_dir).take_while(|(a, b)| a == b).count();
    let mut out = "../".repeat(from.len() - common);
    for part in &to_dir[common..] {
        out.push_str(part);
        out.push('/');
    }
    out.push_str(name[0]);
    out.push_str(".md");
    out
}

fn is_external(target: &str) -> bool {
    target.starts_with("http://") || target.starts_with("https://") || target.starts_with("mailto:")
}

/// The first `# ` heading of `text`, if any.
fn first_title(text: &str) -> Option<String> {
    markdown::parse(text).into_iter().find_map(|b| match b {
        markdown::Block::Heading {
            level: 1, spans, ..
        } => Some(markdown::plain_text(&spans)),
        _ => None,
    })
}

/// `text` cut at its `## ` headings (not inside fenced code): the part
/// before the first, then each heading's words and its part.
fn split_h2(text: &str) -> (String, Vec<(String, String)>) {
    let mut head = String::new();
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced && let Some(title) = line.strip_prefix("## ") {
            parts.push((title.trim().to_string(), String::new()));
            continue;
        }
        let into = match parts.last_mut() {
            Some((_, body)) => body,
            None => &mut head,
        };
        into.push_str(line);
        into.push('\n');
    }
    (head, parts)
}

/// A changelog section's version from its heading: `[0.4.3] — 2026-12-20`
/// → `0.4.3`, `[Unreleased]` → `unreleased`.
fn version_of(heading: &str) -> String {
    let inner = heading
        .strip_prefix('[')
        .and_then(|h| h.split_once(']'))
        .map_or(heading, |(v, _)| v);
    inner.trim().to_lowercase()
}

/// What to show for the editor's version at a start (ADR-117).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhatsNew {
    /// Open Help on the version's changes, then save the version.
    Show,
    /// Only save the version (a first start: nothing is new to you).
    Record,
    /// Seen already.
    Nothing,
}

/// Decide [`WhatsNew`] from the version last seen (`help.last_seen_version`),
/// whether the settings file had anything at all, and the editor's
/// version. An editor that ran before this setting existed (settings
/// but no version) shows it: it is an update.
pub fn whats_new(last_seen: Option<&str>, has_settings: bool, version: &str) -> WhatsNew {
    match last_seen {
        Some(v) if v == version => WhatsNew::Nothing,
        Some(_) => WhatsNew::Show,
        None if has_settings => WhatsNew::Show,
        None => WhatsNew::Record,
    }
}

/// The page F1 opens: the selected node's class page when there is
/// one, else the index.
pub fn f1_page(bundle: &Bundle, selected_class: Option<&str>) -> String {
    selected_class
        .map(|c| format!("nodes/{c}"))
        .filter(|id| bundle.find(id).is_some())
        .unwrap_or_else(|| "index".to_string())
}

impl Bundle {
    /// Help for the editor's version, its node pages from `classes`.
    pub fn build(classes: &ClassDB) -> Self {
        Self::build_for(classes, VERSION)
    }

    /// [`build`](Self::build) for `version`.
    pub fn build_for(classes: &ClassDB, version: &str) -> Self {
        let mut pages: Vec<Page> = Vec::new();
        // Where each bundled file of the repository went, for links.
        let mut files: HashMap<String, String> = HashMap::new();
        // The guides.
        let mut guides = Vec::new();
        for (name, text) in GUIDES {
            let id = format!("guides/{name}");
            files.insert(format!("docs/guides/{name}.md"), id.clone());
            let title = first_title(text).unwrap_or_else(|| name.replace('-', " "));
            guides.push((id, title, *text));
        }
        files.insert("crates/ember-script/API.md".into(), "api/index".into());
        files.insert("CHANGELOG.md".into(), "changes/index".into());
        let rewrite = |text: &str, source: &str, id: &str| -> String {
            markdown::rewrite_links(text, |target| {
                if is_external(target) || target.starts_with('#') {
                    return Some(target.to_string());
                }
                let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
                let repo = join(dir_of(source), path)?;
                let to = files.get(&repo)?;
                let mut link = relative(id, to);
                if !anchor.is_empty() {
                    let _ = write!(link, "#{anchor}");
                }
                Some(link)
            })
        };

        // The Luau API: its head, then a page a section.
        let (head, sections) = split_h2(LUAU_API);
        let source = "crates/ember-script/API.md";
        let mut api = Vec::new();
        for (heading, body) in &sections {
            let title = heading.replace('`', "");
            let id = format!("api/{}", markdown::slug(&title));
            let text = format!("# {title}\n\n{body}");
            api.push(
                Page::new(&id, &title, "Luau API", Section::Api)
                    .with_markdown(rewrite(&text, source, &id)),
            );
        }
        let mut index = rewrite(&head, source, "api/index");
        index += "\n## Sections\n\n";
        for p in &api {
            let _ = writeln!(index, "- [{}]({})", p.title, relative("api/index", &p.id));
        }
        let api_index = Page::new("api/index", "Luau API", "Scripts, in Luau", Section::Api)
            .with_markdown(index);

        // The changes: the head, then a page a release.
        let (head, releases) = split_h2(CHANGELOG);
        let source = "CHANGELOG.md";
        let mut changes = Vec::new();
        for (heading, body) in &releases {
            let version = version_of(heading);
            let title = if version == "unreleased" {
                "Unreleased".to_string()
            } else {
                heading.replace(['[', ']'], "")
            };
            let id = format!("changes/{version}");
            let text = format!("# {title}\n\n{body}");
            let hint = if version == "unreleased" {
                "Coming in the next release"
            } else {
                "Release notes"
            };
            changes.push(
                Page::new(&id, &title, hint, Section::Changes)
                    .with_markdown(rewrite(&text, source, &id)),
            );
        }
        let mut index = rewrite(&head, source, "changes/index");
        index += "\n## Releases\n\n";
        for p in &changes {
            let _ = writeln!(
                index,
                "- [{}]({})",
                p.title,
                relative("changes/index", &p.id)
            );
        }
        let changes_index = Page::new("changes/index", "All changes", "Changes", Section::Changes)
            .with_markdown(index);

        // The nodes.
        let node_pages = nodes::pages(classes);
        let mut index = String::from(
            "# Nodes\n\nA scene is a tree of nodes. Each kind of node does one thing; \
             add one with Add Node (⌘A or Ctrl+A).\n",
        );
        let mut groups: Vec<&str> = Vec::new();
        for n in &node_pages {
            if !groups.contains(&n.group) {
                groups.push(n.group);
            }
        }
        let order = |g: &str| {
            ember_scene::NodeGroup::ALL
                .iter()
                .position(|x| x.label() == g)
                .unwrap_or(usize::MAX)
        };
        groups.sort_by_key(|g| order(g));
        for g in groups {
            let _ = writeln!(index, "\n## {g}\n");
            for n in node_pages.iter().filter(|n| n.group == g) {
                let _ = writeln!(index, "- [{}]({}.md): {}", n.class, n.class, n.summary);
            }
        }
        let nodes_index = Page::new(
            "nodes/index",
            "Nodes",
            "Every node, by family",
            Section::Nodes,
        )
        .with_markdown(index);

        // The start page.
        let whats_new = whats_new_id(&changes, version);
        let mut start = String::from(
            "# Help\n\nEverything about Ember, here and offline. Search at the left, \
             or press F1 with a node selected to read about it.\n\n## Start here\n\n",
        );
        let _ = writeln!(start, "- [What's new in {version}]({whats_new}.md)");
        start += "- [Every node](nodes/index.md)\n- [The Luau API](api/index.md)\n\
                  - [All changes](changes/index.md)\n\n## Guides\n\n";
        for (id, title, _) in &guides {
            let _ = writeln!(start, "- [{title}]({id}.md)");
        }
        pages.push(
            Page::new("index", "Help", "Where to start", Section::Start).with_markdown(start),
        );
        for (id, title, text) in guides {
            let md = rewrite(text, &format!("docs/{id}.md"), &id);
            pages.push(Page::new(&id, title, "Guide", Section::Guides).with_markdown(md));
        }
        pages.push(api_index);
        pages.extend(api);
        pages.push(nodes_index);
        for n in node_pages {
            let id = format!("nodes/{}", n.class);
            pages.push(Page::new(id, n.class, n.summary, Section::Nodes).with_markdown(n.markdown));
        }
        pages.push(changes_index);
        pages.extend(changes);
        Self {
            pages,
            version: version.to_string(),
        }
    }

    /// The page with `id`.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.pages.iter().position(|p| p.id == id)
    }

    pub fn page(&self, id: &str) -> Option<&Page> {
        self.find(id).map(|i| &self.pages[i])
    }

    /// The page of the editor version's changes.
    pub fn whats_new_page(&self) -> String {
        let changes: Vec<Page> = self
            .pages
            .iter()
            .filter(|p| p.section == Section::Changes)
            .cloned()
            .collect();
        whats_new_id(&changes, &self.version)
    }

    /// Where a link on page `from` goes: a page and the heading's
    /// anchor, if any. `None` for a link out of Help (a web address) or
    /// to nothing.
    pub fn resolve(&self, from: &str, target: &str) -> Option<(usize, Option<String>)> {
        if is_external(target) {
            return None;
        }
        let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
        let anchor = (!anchor.is_empty()).then(|| anchor.to_string());
        if path.is_empty() {
            return Some((self.find(from)?, anchor));
        }
        let id = join(dir_of(from), path)?;
        let id = id.strip_suffix(".md").unwrap_or(&id);
        Some((self.find(id)?, anchor))
    }

    /// The pages that match `query`, best first: a match on the title
    /// (letters in order, as Add Node matches names), then pages whose
    /// text has every word, by how often. An empty query gives every
    /// page in order.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let q = query.trim();
        if q.is_empty() {
            return (0..self.pages.len()).collect();
        }
        let words: Vec<String> = q
            .to_lowercase()
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut hits: Vec<(i64, usize)> = Vec::new();
        for (i, p) in self.pages.iter().enumerate() {
            let title = p.title.to_lowercase();
            let score = if let Some((s, _)) = crate::app::add_node::fuzzy(q, &p.title) {
                100_000 + i64::from(s)
            } else if words.iter().all(|w| title.contains(w.as_str())) {
                50_000
            } else if words.iter().all(|w| p.words.contains(w.as_str())) {
                let n: usize = words
                    .iter()
                    .map(|w| p.words.matches(w.as_str()).count())
                    .sum();
                // Old releases mention everything: they come last.
                let n = n.min(9_999) as i64;
                if p.section == Section::Changes {
                    n / 8
                } else {
                    n
                }
            } else {
                continue;
            };
            hits.push((score, i));
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter().map(|(_, i)| i).collect()
    }

    /// Write the bundle in `dir`: each page as `<id>.md`, and
    /// `index.json` listing them (id, title, hint, section), for the
    /// website (R2). Returns how many pages.
    pub fn write(&self, dir: &Path) -> std::io::Result<usize> {
        let mut index = String::from("{\n  \"version\": ");
        index += &crate::cli::json(&self.version);
        index += ",\n  \"pages\": [\n";
        for (i, p) in self.pages.iter().enumerate() {
            let file = dir.join(format!("{}.md", p.id));
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&file, &p.markdown)?;
            let _ = writeln!(
                index,
                "    {{ \"id\": {}, \"title\": {}, \"hint\": {}, \"section\": {} }}{}",
                crate::cli::json(&p.id),
                crate::cli::json(&p.title),
                crate::cli::json(&p.hint),
                crate::cli::json(p.section.key()),
                if i + 1 < self.pages.len() { "," } else { "" }
            );
        }
        index += "  ]\n}\n";
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("index.json"), index)?;
        Ok(self.pages.len())
    }
}

/// Of `changes`, the page for `version`, else `[Unreleased]`'s, else
/// the changes' index.
fn whats_new_id(changes: &[Page], version: &str) -> String {
    let has = |id: &str| changes.iter().any(|p| p.id == id);
    let want = format!("changes/{}", version.to_lowercase());
    if has(&want) {
        want
    } else if has("changes/unreleased") {
        "changes/unreleased".into()
    } else {
        "changes/index".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> Bundle {
        let classes = crate::cli::with_library(ClassDB::new());
        Bundle::build_for(&classes, "0.4.3")
    }

    #[test]
    fn every_built_in_node_has_a_page_with_a_summary() {
        // From the class database, as `make classes`: a node class added
        // on any branch is checked here.
        let classes = crate::cli::with_library(ClassDB::new());
        let b = Bundle::build_for(&classes, "0.4.3");
        let names = crate::cli::node_classes(&classes);
        assert!(names.len() > 30, "{names:?}");
        for class in names {
            let info = crate::app::add_node::class_info(class);
            assert_ne!(
                info,
                crate::app::add_node::GAME_CLASS,
                "{class} has no help: give it a summary and a description in add_node::class_info"
            );
            assert!(!info.summary.trim().is_empty(), "{class}");
            let page = b.page(&format!("nodes/{class}")).expect(class);
            assert_eq!(page.hint, info.summary);
            for p in crate::cli::properties(&classes, class) {
                assert!(
                    !p.doc.trim().is_empty(),
                    "{class}.{} has no description (its property_doc)",
                    p.name
                );
            }
            let opening: String = info.doc.split(' ').take(2).collect::<Vec<_>>().join(" ");
            assert!(page.markdown.contains(&opening), "{class}");
        }
    }

    #[test]
    fn the_bundle_has_every_part_and_unique_ids() {
        let b = bundle();
        for id in [
            "index",
            "nodes/index",
            "nodes/Sprite",
            "api/index",
            "api/input",
        ] {
            assert!(b.find(id).is_some(), "{id}");
        }
        assert!(b.find("changes/index").is_some());
        // The version being built has its page: a section of its own, or
        // the one that waits for a release.
        let own = format!("changes/{VERSION}");
        assert!(b.find(&own).is_some() || b.find("changes/unreleased").is_some());
        assert!(b.find("changes/0.4.3").is_some());
        for (name, _) in GUIDES {
            assert!(b.find(&format!("guides/{name}")).is_some(), "{name}");
        }
        let mut ids: Vec<&str> = b.pages.iter().map(|p| p.id.as_str()).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "page ids are unique");
        // The node page has its properties, signals and methods.
        let timer = b.page("nodes/Timer").unwrap();
        assert!(timer.markdown.contains("## Properties"));
        assert!(timer.markdown.contains("`timeout`"));
        assert!(timer.markdown.contains("## Methods"));
        // Never the design notes.
        assert!(
            b.pages
                .iter()
                .all(|p| !p.markdown.contains("](../decisions/"))
        );
    }

    #[test]
    fn links_are_rewritten_to_pages_and_every_page_link_resolves() {
        let b = bundle();
        let desktop = b.page("guides/export-desktop").unwrap();
        assert!(
            desktop.markdown.contains("](export-web.md"),
            "a guide's link to a guide stays"
        );
        let demos = b.page("guides/demos").unwrap();
        assert!(
            !demos.markdown.contains("../../demos/"),
            "a link to a file that is not bundled loses its target"
        );
        let mut checked = 0;
        for p in &b.pages {
            for block in markdown::parse(&p.markdown) {
                for target in links_of(&block) {
                    if is_external(&target) {
                        continue;
                    }
                    assert!(
                        b.resolve(&p.id, &target).is_some(),
                        "{}: {target} goes nowhere",
                        p.id
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 100, "{checked}");
    }

    fn links_of(block: &markdown::Block) -> Vec<String> {
        use markdown::Block as B;
        let spans: Vec<&markdown::Span> = match block {
            B::Heading { spans, .. } | B::Paragraph(spans) | B::Quote(spans) => {
                spans.iter().collect()
            }
            B::List(items) => items.iter().flat_map(|i| &i.spans).collect(),
            B::Table { header, rows, .. } => header
                .iter()
                .chain(rows.iter().flatten())
                .flatten()
                .collect(),
            _ => Vec::new(),
        };
        spans.iter().filter_map(|s| s.style.link.clone()).collect()
    }

    #[test]
    fn resolving_relative_links_and_anchors() {
        let b = bundle();
        let sprite = b.find("nodes/Sprite").unwrap();
        assert_eq!(b.resolve("nodes/Timer", "Sprite.md"), Some((sprite, None)));
        let api = b.find("api/nodes").unwrap();
        assert_eq!(
            b.resolve("nodes/Timer", "../api/nodes.md"),
            Some((api, None))
        );
        let timer = b.find("nodes/Timer").unwrap();
        assert_eq!(
            b.resolve("nodes/Timer", "#signals"),
            Some((timer, Some("signals".into())))
        );
        assert_eq!(b.resolve("nodes/Timer", "https://x.org"), None);
        assert_eq!(b.resolve("nodes/Timer", "../../../x.md"), None);
        assert_eq!(b.resolve("nodes/Timer", "Nope.md"), None);
        assert_eq!(relative("changes/0.4.3", "guides/a"), "../guides/a.md");
        assert_eq!(relative("index", "guides/a"), "guides/a.md");
        assert_eq!(relative("guides/b", "guides/a"), "a.md");
        assert_eq!(relative("guides/b", "index"), "../index.md");
    }

    #[test]
    fn search_ranks_titles_first_then_words() {
        let b = bundle();
        let found = b.search("sprite");
        assert_eq!(b.pages[found[0]].id, "nodes/Sprite");
        let found = b.search("anim spr");
        assert_eq!(b.pages[found[0]].id, "nodes/AnimatedSprite");
        // A word only in the text still finds the page.
        let found = b.search("move_and_slide");
        assert!(
            found
                .iter()
                .any(|&i| b.pages[i].id == "nodes/KinematicBody2D")
        );
        assert!(b.search("zzqqxx").is_empty());
        assert_eq!(b.search("  ").len(), b.pages.len());
    }

    #[test]
    fn whats_new_shows_once_per_version_and_not_on_a_first_start() {
        assert_eq!(whats_new(None, false, "0.5.0"), WhatsNew::Record);
        assert_eq!(whats_new(None, true, "0.5.0"), WhatsNew::Show);
        assert_eq!(whats_new(Some("0.4.3"), true, "0.5.0"), WhatsNew::Show);
        assert_eq!(whats_new(Some("0.5.0"), true, "0.5.0"), WhatsNew::Nothing);
    }

    #[test]
    fn whats_new_opens_the_versions_changes_or_unreleased() {
        let b = bundle();
        assert_eq!(b.whats_new_page(), "changes/0.4.3");
        let classes = crate::cli::with_library(ClassDB::new());
        let next = Bundle::build_for(&classes, "9.9.9");
        // A version with no section: what waits for a release, or the
        // list of changes right after one, when nothing waits.
        let page = if next.find("changes/unreleased").is_some() {
            "changes/unreleased"
        } else {
            "changes/index"
        };
        assert_eq!(next.whats_new_page(), page);
        let index = next.page("index").unwrap();
        let link = format!("[What's new in 9.9.9]({page}.md)");
        assert!(index.markdown.contains(&link));
    }

    #[test]
    fn f1_opens_the_selected_nodes_page_or_the_index() {
        let b = bundle();
        assert_eq!(f1_page(&b, Some("Sprite")), "nodes/Sprite");
        assert_eq!(f1_page(&b, Some("NotAClass")), "index");
        assert_eq!(f1_page(&b, None), "index");
    }

    #[test]
    fn the_bundle_writes_as_plain_files_with_an_index() {
        let b = bundle();
        let dir = std::env::temp_dir().join(format!("ember-help-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let n = b.write(&dir).unwrap();
        assert_eq!(n, b.pages.len());
        let sprite = std::fs::read_to_string(dir.join("nodes/Sprite.md")).unwrap();
        assert!(sprite.starts_with("# Sprite"));
        let index: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("index.json")).unwrap())
                .unwrap();
        assert_eq!(index["pages"].as_array().unwrap().len(), n);
        assert_eq!(index["pages"][0]["id"], "index");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_docs_command_takes_one_folder() {
        use crate::cli::Command;
        assert_eq!(
            Command::parse(&["docs".into(), "out".into()]),
            Some(Ok(Command::Docs { out: "out".into() }))
        );
        assert!(matches!(Command::parse(&["docs".into()]), Some(Err(_))));
    }

    #[test]
    fn split_at_h2_ignores_code() {
        let (head, parts) = split_h2("# T\nintro\n## A\na\n```\n## not\n```\n## B\nb\n");
        assert_eq!(head, "# T\nintro\n");
        assert_eq!(parts.len(), 2);
        assert!(parts[0].1.contains("## not"));
        assert_eq!(version_of("[0.4.3] — 2026-12-20"), "0.4.3");
        assert_eq!(version_of("[Unreleased]"), "unreleased");
    }
}
