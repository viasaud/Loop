//! A search-field filter such as `chrome cpu>10 mem>1GB`, `port:3000`, or `is:suspended`.

use crate::models::Pid;
use crate::processes::last_component;

/// What a filter is tested against: either one process or a whole app.
#[derive(Clone, Debug, Default)]
pub struct QuerySubject {
    pub name: String,
    pub path: String,
    pub cpu: f64,
    pub memory: u64,
    pub power: f64,
    pub network: f64,
    pub disk: f64,
    pub pids: Vec<Pid>,
    pub users: Vec<String>,
    pub is_suspended: bool,
    pub ports: Vec<u16>,
    /// True when macOS will not share this subject's power and disk figures.
    pub is_restricted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Cpu,
    Memory,
    Power,
    Network,
    Disk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Greater,
    Less,
    GreaterOrEqual,
    LessOrEqual,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    Text(String),
    Compare(Field, Comparison, f64),
    Pid(Pid),
    User(String),
    Port(u16),
    Flag(String, bool),
}

#[derive(Clone, Debug, Default)]
pub struct ProcessQuery {
    pub terms: Vec<Term>,
    /// Words that look like a filter but could not be read, such as `mem>1gig` or `is:suspend`.
    /// They are left out of the match and reported, so a typo never reads as "everything matches".
    pub unrecognised: Vec<String>,
}

const FLAGS: &[&str] = &["suspended", "paused"];
const KEYS: &[&str] = &["is", "not", "pid", "port", "user", "name"];

impl ProcessQuery {
    pub fn new(text: &str) -> ProcessQuery {
        let mut q = ProcessQuery::default();
        for token in tokenize(&normalise(text)) {
            match parse(&token) {
                Some(t) => q.terms.push(t),
                None => q.unrecognised.push(token),
            }
        }
        q
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// True when the filter names one process outright: by number, port or owner.
    pub fn targets_members(&self) -> bool {
        self.terms.iter().any(|t| matches!(t, Term::Pid(_) | Term::Port(_) | Term::User(_)))
    }

    /// True when the filter has something that can single out one process of an app: a name, a
    /// number, a port or an owner. Figures and states describe the app as a whole.
    pub fn has_identity_terms(&self) -> bool {
        self.terms.iter().any(|t| matches!(t, Term::Text(_) | Term::Pid(_) | Term::User(_) | Term::Port(_)))
    }

    /// Whether `s` passes the terms `scope` selects.
    pub fn matches(&self, s: &QuerySubject, scope: Scope) -> bool {
        self.terms.iter().filter(|t| scope.includes(t)).all(|t| term_holds(t, s))
    }
}

/// Which of a filter's terms a test takes into account: all of them, only those that can
/// single out a process (to decide which of an app's processes the filter is about), or only
/// the figures and states, which describe the app as a whole.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Identity,
    Figures,
}

impl Scope {
    fn includes(self, term: &Term) -> bool {
        let is_figure = matches!(term, Term::Compare(..) | Term::Flag(..));
        match self {
            Scope::All => true,
            Scope::Identity => !is_figure,
            Scope::Figures => is_figure,
        }
    }
}

fn term_holds(term: &Term, s: &QuerySubject) -> bool {
    match term {
        Term::Text(text) => text_matches(text, s),
        Term::Compare(field, cmp, value) => {
            let actual = match field {
                Field::Cpu => s.cpu,
                Field::Memory => s.memory as f64,
                Field::Power => s.power,
                Field::Network => s.network,
                Field::Disk => s.disk,
            };
            // A figure macOS keeps to itself is unknown, not zero: it is neither above nor
            // below anything.
            if s.is_restricted && matches!(field, Field::Power | Field::Disk) {
                return false;
            }
            match cmp {
                Comparison::Greater => actual > *value,
                Comparison::Less => actual < *value,
                Comparison::GreaterOrEqual => actual >= *value,
                Comparison::LessOrEqual => actual <= *value,
            }
        }
        Term::Pid(pid) => s.pids.contains(pid),
        Term::User(user) => s.users.iter().any(|u| u.to_lowercase() == *user),
        Term::Port(port) => s.ports.contains(port),
        Term::Flag(flag, negated) => match flag.as_str() {
            "suspended" | "paused" => s.is_suspended != *negated,
            _ => true,
        },
    }
}

/// "cpu > 10", "mem>1 GB" and "port: 3000" mean what they would without the spaces, so the
/// spaces go.
pub fn normalise(text: &str) -> String {
    // The typeface draws >= and <= as ≥ and ≤, so a filter copied from the screen may hold either.
    let text = text.replace('≥', ">=").replace('≤', "<=");
    let mut words: Vec<String> = Vec::new();
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        match words.last_mut() {
            Some(last) if joins(last, word) => last.push_str(word),
            _ => words.push(word.to_string()),
        }
    }
    words.join(" ")
}

/// True when `word` finishes what `last` started: a field and its comparison ("cpu", ">", "10"),
/// a figure and its unit (">1", "GB"), or a key and its value ("port:", "3000").
fn joins(last: &str, word: &str) -> bool {
    let is_field = |text: &str| field_named(&last_word(text).to_lowercase()).is_some();
    let operator = [">=", "<=", ">", "<"].into_iter().find(|o| last.ends_with(o));
    if operator.is_some_and(|o| is_field(&last[..last.len() - o.len()])) {
        return true;
    }
    if is_field(last) && word.starts_with(['>', '<']) {
        return true;
    }
    let before_figure = last.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    if before_figure.len() < last.len() && before_figure.ends_with(['>', '<', '=']) && is_unit(word) {
        return true;
    }
    last.strip_suffix(':').is_some_and(|key| KEYS.contains(&last_word(key).to_lowercase().as_str()))
}

/// The run of letters and digits a word ends with: "(cpu" ends with "cpu".
fn last_word(text: &str) -> &str {
    text.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or("")
}

/// A unit as the table writes it after a figure: %, W, mW, or a size or rate such as GB or KB/s.
fn is_unit(word: &str) -> bool {
    let lower = word.to_lowercase();
    let size = lower.strip_suffix("/s").unwrap_or(&lower);
    let size = size.strip_suffix('b').unwrap_or(size);
    matches!(lower.as_str(), "%" | "w" | "mw") || matches!(size, "k" | "m" | "g" | "t")
}

/// The filter's words as the filter reads them, for editing one of them in place.
pub fn words(text: &str) -> Vec<String> {
    tokenize(&normalise(text))
}

/// Splits on spaces, keeping "quoted phrases" whole.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut delimiter: Option<char> = None;
    for c in text.chars() {
        if let Some(open) = delimiter {
            current.push(c);
            if c == open {
                delimiter = None;
            }
        } else if c == '"' && (current.is_empty() || current.ends_with(':')) {
            delimiter = Some(c);
            current.push(c);
        } else if c == ' ' {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

pub fn parse(token: &str) -> Option<Term> {
    let count = token.chars().count();
    // A phrase still being typed, with its closing quote yet to come, is the phrase so far.
    if count >= 2 && token.starts_with('"') && !token[1..].contains('"') {
        return Some(Term::Text(token[1..].to_lowercase()));
    }
    if count >= 2 && token.starts_with('"') && token.ends_with('"') {
        let phrase = token[1..token.len() - 1].to_lowercase();
        return if phrase.is_empty() { None } else { Some(Term::Text(phrase)) };
    }

    for (symbol, cmp) in [('>', Comparison::Greater), ('<', Comparison::Less)] {
        let Some(i) = token.find(symbol) else { continue };
        let key = token[..i].to_lowercase();
        let mut value_text = &token[i + 1..];
        let mut cmp = cmp;
        if let Some(rest) = value_text.strip_prefix('=') {
            value_text = rest;
            cmp = if cmp == Comparison::Greater { Comparison::GreaterOrEqual } else { Comparison::LessOrEqual };
        }
        let Some(field) = field_named(&key) else { break };
        let value = match field {
            Field::Cpu => value_text.replace('%', "").parse::<f64>().ok(),
            Field::Power => parse_power(value_text),
            Field::Memory | Field::Network | Field::Disk => parse_size(value_text),
        };
        // "nan" and "inf" parse as numbers but compare as nothing sensible.
        return value.filter(|v| v.is_finite()).map(|v| Term::Compare(field, cmp, v));
    }

    if let Some(colon) = token.find(':') {
        let key = token[..colon].to_lowercase();
        // A quoted value ("name:\"foo bar\"") is the phrase without its quotes.
        let value = token[colon + 1..].trim_matches('"');
        match key.as_str() {
            "name" => return if value.is_empty() { None } else { Some(Term::Text(value.to_lowercase())) },
            "pid" => return value.parse().ok().map(Term::Pid),
            "user" => return if value.is_empty() { None } else { Some(Term::User(value.to_lowercase())) },
            "port" => return value.parse().ok().map(Term::Port),
            "is" | "not" => {
                // The start of a state is enough when only one state starts that way: "is:susp".
                let wanted = value.to_lowercase();
                let matches: Vec<&str> = match FLAGS.iter().copied().find(|f| *f == wanted) {
                    Some(exact) => vec![exact],
                    None if wanted.is_empty() => vec![],
                    None => FLAGS.iter().copied().filter(|f| f.starts_with(&wanted)).collect(),
                };
                return if matches.len() == 1 { Some(Term::Flag(matches[0].to_string(), key == "not")) } else { None };
            }
            _ => {
                // A key nobody defined is a typo, not a name to search for.
                if !key.is_empty() && key.chars().all(char::is_alphabetic) {
                    return None;
                }
            }
        }
    }
    // "cpu=10" is a comparison written with a sign the filter does not have.
    if let Some(eq) = token.find('=') && field_named(&token[..eq].to_lowercase()).is_some() {
        return None;
    }
    Some(Term::Text(token.to_lowercase()))
}

fn field_named(name: &str) -> Option<Field> {
    match name {
        "cpu" => Some(Field::Cpu),
        "mem" | "memory" | "ram" => Some(Field::Memory),
        "power" | "energy" => Some(Field::Power),
        "net" | "network" => Some(Field::Network),
        "disk" | "io" => Some(Field::Disk),
        _ => None,
    }
}

/// "1GB", "500mb", "1.5g", "200k" and bare numbers (megabytes) all work.
pub fn parse_size(text: &str) -> Option<f64> {
    let lower = text.to_lowercase().replace("/s", "");
    let digits: String = lower.chars().take_while(|c| c.is_numeric() || *c == '.').collect();
    let number: f64 = digits.parse().ok()?;
    let unit = lower[digits.len()..].trim();
    match unit {
        "b" => Some(number),
        "k" | "kb" => Some(number * 1024.0),
        "" | "m" | "mb" => Some(number * 1024.0 * 1024.0),
        "g" | "gb" => Some(number * 1024.0 * 1024.0 * 1024.0),
        "t" | "tb" => Some(number * 1024.0 * 1024.0 * 1024.0 * 1024.0),
        _ => None,
    }
}

pub(crate) fn parse_power(text: &str) -> Option<f64> {
    let lower = text.to_lowercase();
    if let Some(n) = lower.strip_suffix("mw") {
        return n.parse::<f64>().ok().map(|v| v / 1000.0);
    }
    if let Some(n) = lower.strip_suffix('w') {
        return n.parse().ok();
    }
    lower.parse().ok()
}

/// A word is looked for in the name and in the file's own name. The folders above it only count
/// when the word is itself a path ("/opt/homebrew"): otherwise "core" would match everything in
/// `CoreServices`.
fn text_matches(text: &str, s: &QuerySubject) -> bool {
    if s.name.to_lowercase().contains(text) {
        return true;
    }
    let path = s.path.to_lowercase();
    if text.contains('/') { path.contains(text) } else { last_component(&path).contains(text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_after_a_key_keeps_the_phrase_whole() {
        assert_eq!(tokenize("name:\"foo bar\" cpu>1"), vec!["name:\"foo bar\"", "cpu>1"]);
        assert_eq!(parse("name:\"foo bar\""), Some(Term::Text("foo bar".into())));
        assert_eq!(parse("user:\"Root\""), Some(Term::User("root".into())));
    }

    #[test]
    fn non_finite_figures_are_unreadable() {
        for t in ["cpu>nan", "cpu>inf", "cpu<infinity", "power>nan"] {
            assert_eq!(parse(t), None, "{t}");
        }
        assert_eq!(parse("cpu>10"), Some(Term::Compare(Field::Cpu, Comparison::Greater, 10.0)));
    }
}
