//! How `system_boundary.rs` reads a Rust source: without comments and test code, and with the `use` trees taken apart. This is not a
//! Rust parser: it knows comments, literals, braces and imports, and says so when one of them does not end.

/// A line of a source that has code on it.
#[derive(Debug)]
pub(super) struct Line {
    pub(super) number: usize,
    /// The line without its comments.
    pub(super) code: String,
    /// The line without its comments and without the text of its literals.
    bare: String,
}

/// A source file without its test code.
#[derive(Debug, Default)]
pub(super) struct Production {
    /// The lines that count.
    pub(super) lines: Vec<Line>,
    /// The modules declared as test code whose text is in files of their own.
    pub(super) test_modules: Vec<String>,
}

/// Why a source cannot be read, and the line where the trouble begins.
#[derive(Debug)]
pub(super) struct Unread {
    pub(super) line: usize,
    pub(super) why: &'static str,
}

/// One name that a `use` tree brings in.
#[derive(Debug)]
pub(super) struct Import {
    pub(super) line: usize,
    pub(super) path: Vec<String>,
    pub(super) alias: Option<String>,
}

/// A source in two readings that have the same lines.
#[derive(Debug, Default)]
struct Stripped {
    code: String,
    bare: String,
    line: usize,
}

impl Stripped {
    /// Takes `character` into both readings, as far as they want it; a line break goes into both.
    fn take(&mut self, character: char, in_code: bool, in_bare: bool) {
        let is_break = character == '\n';
        if is_break {
            self.line += 1;
        }
        if is_break || in_code {
            self.code.push(character);
        }
        if is_break || in_bare {
            self.bare.push(character);
        }
    }

    fn source(&mut self, character: char) {
        self.take(character, true, true);
    }

    fn literal(&mut self, character: char) {
        self.take(character, true, false);
    }

    fn comment(&mut self, character: char) {
        self.take(character, false, false);
    }

    fn unread(&self, why: &'static str) -> Unread {
        Unread {
            line: self.line + 1,
            why,
        }
    }
}

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The number of `#` of the raw string that begins at `at` (`r"`, `br#"`, `cr##"`), and how long its opening is.
fn raw_string_opening(text: &[char], at: usize) -> Option<(usize, usize)> {
    let is_inside_a_name = |index: usize| index > 0 && is_name(text[index - 1]);
    let has_prefix = at > 0 && matches!(text[at - 1], 'b' | 'c') && !is_inside_a_name(at - 1);
    if text[at] != 'r' || (is_inside_a_name(at) && !has_prefix) {
        return None;
    }
    let hashes = text[at + 1..]
        .iter()
        .take_while(|character| **character == '#')
        .count();
    (text.get(at + 1 + hashes) == Some(&'"')).then_some((hashes, hashes + 2))
}

/// Where the block comment that begins at `at` ends; block comments nest.
fn block_comment(text: &[char], mut at: usize, into: &mut Stripped) -> Result<usize, Unread> {
    let unread = into.unread("this comment does not end");
    // the words on both sides stay apart
    into.take(' ', true, true);
    let mut depth = 0usize;
    while at < text.len() {
        let pair = (text[at], text.get(at + 1).copied());
        let step = match pair {
            ('/', Some('*')) => {
                depth += 1;
                2
            }
            ('*', Some('/')) => {
                depth -= 1;
                2
            }
            (character, _) => {
                into.comment(character);
                1
            }
        };
        at += step;
        if depth == 0 {
            return Ok(at);
        }
    }
    Err(unread)
}

/// Takes the literal whose text begins at `at` and ends with `quote` and `hashes` times `#`; where it ends.
fn literal(
    text: &[char],
    mut at: usize,
    quote: char,
    raw_hashes: Option<usize>,
    into: &mut Stripped,
) -> Result<usize, Unread> {
    let unread = into.unread("this literal does not end");
    let hashes = raw_hashes.unwrap_or(0);
    while at < text.len() {
        let character = text[at];
        if character == '\\' && raw_hashes.is_none() {
            into.literal(character);
            if let Some(escaped) = text.get(at + 1) {
                into.literal(*escaped);
            }
            at += 2;
            continue;
        }
        let closes = character == quote
            && text
                .get(at + 1..at + 1 + hashes)
                .is_some_and(|after| after.iter().all(|sign| *sign == '#'));
        if closes {
            for sign in &text[at..=at + hashes] {
                into.source(*sign);
            }
            return Ok(at + 1 + hashes);
        }
        into.literal(character);
        at += 1;
    }
    Err(unread)
}

fn strip(source: &str) -> Result<Stripped, Unread> {
    let text: Vec<char> = source.chars().collect();
    let mut into = Stripped::default();
    let mut at = 0;
    while at < text.len() {
        let character = text[at];
        let next = text.get(at + 1).copied();
        if character == '/' && next == Some('/') {
            while at < text.len() && text[at] != '\n' {
                at += 1;
            }
        } else if character == '/' && next == Some('*') {
            at = block_comment(&text, at, &mut into)?;
        } else if let Some((hashes, length)) = raw_string_opening(&text, at) {
            for sign in &text[at..at + length] {
                into.source(*sign);
            }
            at = literal(&text, at + length, '"', Some(hashes), &mut into)?;
        } else if character == '"' {
            into.source(character);
            at = literal(&text, at + 1, '"', None, &mut into)?;
        } else if character == '\'' && (next == Some('\\') || text.get(at + 2) == Some(&'\'')) {
            // a character literal; any other `'` begins a lifetime or a label
            into.source(character);
            at = literal(&text, at + 1, '\'', None, &mut into)?;
        } else {
            into.source(character);
            at += 1;
        }
    }
    Ok(into)
}

fn is_test_attribute(line: &str) -> bool {
    line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test,")
}

/// A line that declares a module.
enum Module<'a> {
    /// `mod name;`: its text is in files of their own.
    InFiles(&'a str),
    /// `mod name {`: its text follows.
    Inline,
}

fn module_declared(line: &str) -> Option<Module<'_>> {
    let item = ["pub(crate) ", "pub(super) ", "pub "]
        .iter()
        .find_map(|visibility| line.strip_prefix(visibility))
        .unwrap_or(line);
    let module = item.strip_prefix("mod ")?;
    match module.strip_suffix(';') {
        Some(name) => Some(Module::InFiles(name)),
        None => module.ends_with('{').then_some(Module::Inline),
    }
}

/// How many blocks `bare` opens, less the number it closes.
fn depth_change(bare: &str) -> i64 {
    bare.chars().fold(0, |depth, character| match character {
        '{' => depth + 1,
        '}' => depth - 1,
        _ => depth,
    })
}

/// Takes the lines of the test module that `opening` begins, its closing brace included.
fn skip_module(opening: &Line, lines: &mut impl Iterator<Item = Line>) -> Result<(), Unread> {
    let mut depth = depth_change(&opening.bare);
    for line in lines {
        depth += depth_change(&line.bare);
        if depth <= 0 {
            // rustfmt puts the closing brace on a line of its own; anything else there would be left out unread
            return (line.code.trim() == "}").then_some(()).ok_or(Unread {
                line: line.number,
                why: "code follows the closing brace of a test module on its line",
            });
        }
    }
    Err(Unread {
        line: opening.number,
        why: "the closing brace of this test module is not found",
    })
}

pub(super) fn production(source: &str) -> Result<Production, Unread> {
    let stripped = strip(source)?;
    let mut lines = stripped
        .code
        .lines()
        .zip(stripped.bare.lines())
        .enumerate()
        .map(|(index, (code, bare))| Line {
            number: index + 1,
            code: code.to_string(),
            bare: bare.to_string(),
        });
    let mut found = Production::default();
    let mut is_under_test_attribute = false;
    while let Some(line) = lines.next() {
        let trimmed = line.code.trim();
        if trimmed.is_empty() {
            continue;
        }
        // more attributes may stand between the test attribute and its item
        if is_test_attribute(trimmed) || (is_under_test_attribute && trimmed.starts_with("#[")) {
            is_under_test_attribute = true;
            continue;
        }
        let module = module_declared(trimmed).filter(|_| is_under_test_attribute);
        is_under_test_attribute = false;
        match module {
            Some(Module::InFiles(name)) => found.test_modules.push(name.to_string()),
            Some(Module::Inline) => skip_module(&line, &mut lines)?,
            None => found.lines.push(line),
        }
    }
    Ok(found)
}

/// The parts of the inside of a group, split at the commas that are not inside a group of their own.
fn group_parts(inside: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut depth = 0i64;
    for character in inside.chars() {
        if character == ',' && depth == 0 {
            parts.push(std::mem::take(&mut part));
            continue;
        }
        depth += depth_change(character.encode_utf8(&mut [0; 4]));
        part.push(character);
    }
    parts.push(part);
    parts
}

/// Takes `tree`, which stands below `prefix`, apart into one import for each name.
fn expand(tree: &str, prefix: &[String], line: usize, into: &mut Vec<Import>) {
    let (head, group) = match tree.split_once('{') {
        Some((head, rest)) => (head, Some(rest.rsplit_once('}').map_or(rest, |cut| cut.0))),
        None => (tree, None),
    };
    let (head, alias) = match head.split_once(" as ") {
        Some((head, alias)) => (head, Some(alias.trim().to_string())),
        None => (head, None),
    };
    let mut path = prefix.to_vec();
    let segments = head.split("::").map(str::trim);
    path.extend(
        segments
            .filter(|segment| !segment.is_empty())
            .map(str::to_string),
    );
    if let Some(inside) = group {
        for part in group_parts(inside) {
            expand(part.trim(), &path, line, into);
        }
        return;
    }
    // `self` in a group names the module that the group stands below
    if path.last().is_some_and(|last| last == "self") {
        path.pop();
    }
    if !path.is_empty() {
        into.push(Import { line, path, alias });
    }
}

/// Every name that the `use` declarations of `lines` bring in, with the line on which the declaration begins.
pub(super) fn imports(lines: &[Line]) -> Vec<Import> {
    let mut found = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for line in lines {
        // the words and signs of the line, each `use` and `;` found in turn
        let mut rest = line.bare.as_str();
        loop {
            if let Some((began, tree)) = open.as_mut() {
                let Some((end, after)) = rest.split_once(';') else {
                    tree.push_str(rest);
                    tree.push(' ');
                    break;
                };
                tree.push_str(end);
                let words: Vec<&str> = tree.split_whitespace().collect();
                expand(&words.join(" "), &[], *began, &mut found);
                open = None;
                rest = after;
                continue;
            }
            let Some(after) = after_use_keyword(rest) else {
                break;
            };
            open = Some((line.number, String::new()));
            rest = after;
        }
    }
    found
}

/// What follows the first keyword `use` that begins a declaration (`use<..>` in a type does not).
fn after_use_keyword(text: &str) -> Option<&str> {
    text.match_indices("use").find_map(|(index, word)| {
        let (until, from) = text.split_at_checked(index)?;
        let before = until.chars().next_back();
        let after = from.strip_prefix(word)?;
        let begins = !before.is_some_and(is_name)
            && (after.is_empty() || after.starts_with([' ', '{', ':']));
        begins.then_some(after)
    })
}
