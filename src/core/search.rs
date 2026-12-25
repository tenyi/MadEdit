//! Text search: pattern compilation, line-oriented and whole-document matching, replacement.
//!
//! Everything here is independent of the UI. Two matching engines share one navigation
//! contract ([`find_in_lines`] and [`find_in_spans`]): a pattern that can match a line break
//! is matched on the whole document joined into one text ([`JoinedText`]), every other
//! pattern line by line, which never copies the document. The app owns the caches
//! (`app::find::LiveSearch`) and translates [`SearchError`] when it is shown.

use std::fmt;
use std::ops::Range;

use regex::{Captures, RegexBuilder};
use serde::{Deserialize, Serialize};

use super::editor::{EditorState, TextPosition, char_to_byte};

/// 正規表達式方言。`Unix` 是現有的 `regex` crate（RE2 語法），`Perl` 額外支援環視與
/// 反向引用（`fancy-regex`），`UltraEdit` 先把 UE 老語法（`%` `$` `?` `*` `^t` …）翻譯
/// 成 Perl 語法再編譯，不自建引擎。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum RegexFlavor {
    #[default]
    Unix,
    Perl,
    UltraEdit,
}

/// 搜尋匹配選項
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    pub flavor: RegexFlavor,
}

impl SearchOptions {
    pub fn new(match_case: bool, whole_word: bool, use_regex: bool) -> Self {
        Self {
            match_case,
            whole_word,
            use_regex,
            flavor: RegexFlavor::default(),
        }
    }
}

/// Why a search could not run. The core reports only the kind of failure; the app
/// translates it when it is shown, so no user-facing text lives here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// The query is empty.
    EmptyQuery,
    /// The regular expression did not compile. The `regex` crate's message explains why.
    InvalidRegex(String),
    /// The pattern is valid but too large for the regex engine's size limit.
    PatternTooLarge,
    /// The pattern compiled, but matching it against the text gave up: the backtracking
    /// engine used by the Perl and UltraEdit dialects hit its backtrack or stack limit.
    MatchLimit,
    /// A hex query is empty.
    EmptyHexQuery,
    /// A hex query contains a character that is not an ASCII hex digit.
    HexDigit(char),
    /// A hex query has an odd number of digits, so its last one is not a whole byte.
    OddHexLength,
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyQuery => write!(f, "the search text is empty"),
            Self::InvalidRegex(msg) => write!(f, "invalid regular expression: {msg}"),
            Self::PatternTooLarge => {
                write!(f, "the search text is too long to build a pattern from")
            }
            Self::MatchLimit => {
                write!(
                    f,
                    "the regular expression is too complex to match against this text"
                )
            }
            Self::EmptyHexQuery => write!(f, "the hex pattern is empty"),
            Self::HexDigit(c) => write!(f, "invalid hex character: {c}"),
            Self::OddHexLength => write!(f, "the hex pattern must have an even number of digits"),
        }
    }
}

impl std::error::Error for SearchError {}

/// 解析十六進位搜尋字串（支援如 "48 65 6C 6C 6F" 或 "48656C6C6F" 或 "0x48 0x65"）
pub fn parse_hex_query(query: &str) -> Result<Vec<u8>, SearchError> {
    let clean = query
        .replace("0x", "")
        .replace("0X", "")
        .replace([' ', '\t', '\r', '\n', ',', '-'], "");

    if clean.is_empty() {
        return Err(SearchError::EmptyHexQuery);
    }
    // 先確認全為 ASCII 十六進位數字：之後以位元組切片取兩字一組才安全（中文等多位元組字元會切在字元中間而 panic）
    if let Some(c) = clean.chars().find(|c| !c.is_ascii_hexdigit()) {
        return Err(SearchError::HexDigit(c));
    }
    if !clean.len().is_multiple_of(2) {
        return Err(SearchError::OddHexLength);
    }

    let mut bytes = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        bytes.push(
            u8::from_str_radix(&clean[i..i + 2], 16)
                .expect("every pair was checked to be ASCII hex digits"),
        );
    }
    Ok(bytes)
}

/// 編譯好的搜尋比對式：字面與 Unix 方言走 `regex` crate，Perl 與 UltraEdit 方言走
/// `fancy-regex`（後者先翻譯成 Perl 語法）。兩種引擎共用同一套查詢介面。
#[derive(Debug, Clone)]
pub enum SearchRegex {
    Re(regex::Regex),
    Fancy(fancy_regex::Regex),
}

/// 一次匹配的捕獲群組：`full()` 給整體匹配範圍，`expand()` 展開取代串。
#[derive(Debug)]
pub enum RegexCaptures<'a> {
    Re(&'a Captures<'a>),
    Fancy(&'a fancy_regex::Captures<'a>),
}

impl RegexCaptures<'_> {
    /// The whole-match `(start, end)` byte range, skipped when it is empty.
    pub fn full(&self) -> Option<(usize, usize)> {
        let (s, e) = match self {
            Self::Re(c) => {
                let m = c.get(0)?;
                (m.start(), m.end())
            }
            Self::Fancy(c) => {
                let m = c.get(0)?;
                (m.start(), m.end())
            }
        };
        (s != e).then_some((s, e))
    }

    /// 展開 Perl 記法的捕獲引用（`$1`、`$0`）；方言專用記號（`^1`、`\1`）已由
    /// [`replacement_for`] 先翻譯成這套記法。字面 `$` 由翻譯時寫成 `$$`。
    pub fn expand(&self, rep: &str) -> String {
        let mut out = String::new();
        match self {
            Self::Re(c) => c.expand(rep, &mut out),
            Self::Fancy(c) => c.expand(rep, &mut out),
        }
        out
    }
}

impl SearchRegex {
    pub fn is_match(&self, text: &str) -> Result<bool, SearchError> {
        match self {
            Self::Re(re) => Ok(re.is_match(text)),
            Self::Fancy(re) => re.is_match(text).map_err(match_limit),
        }
    }

    /// All non-empty matches as `(start, end)` byte ranges, in document order.
    pub fn match_spans(&self, text: &str) -> Result<Vec<(usize, usize)>, SearchError> {
        match self {
            Self::Re(re) => Ok(re
                .find_iter(text)
                .filter(|m| m.start() != m.end())
                .map(|m| (m.start(), m.end()))
                .collect()),
            // The fancy iterator does not advance past an error and would return it
            // forever, so the first one must end the scan.
            Self::Fancy(re) => {
                let mut out = Vec::new();
                for m in re.find_iter(text) {
                    let m = m.map_err(match_limit)?;
                    if m.start() != m.end() {
                        out.push((m.start(), m.end()));
                    }
                }
                Ok(out)
            }
        }
    }

    /// The number of non-empty matches in `text`, without collecting a Vec of spans.
    pub fn count_non_empty(&self, text: &str) -> Result<usize, SearchError> {
        match self {
            Self::Re(re) => Ok(re.find_iter(text).filter(|m| m.start() != m.end()).count()),
            Self::Fancy(re) => {
                let mut count = 0;
                for m in re.find_iter(text) {
                    let m = m.map_err(match_limit)?;
                    count += usize::from(m.start() != m.end());
                }
                Ok(count)
            }
        }
    }

    /// Non-empty matches as `(start column, end column)` character positions, in order.
    /// The byte spans are converted incrementally, each byte visited once, so this stays
    /// O(n) in the line length instead of rescanning the prefix for every match.
    pub fn char_spans(&self, line: &str) -> Result<Vec<(usize, usize)>, SearchError> {
        let mut out = Vec::new();
        let mut col = 0usize;
        let mut byte = 0usize;
        for (s, e) in self.match_spans(line)? {
            col += line[byte..s].chars().count();
            let start_col = col;
            col += line[s..e].chars().count();
            out.push((start_col, col));
            byte = e;
        }
        Ok(out)
    }

    /// Replaces every match in `text` and returns the new text with the number of
    /// replacements. The replacement codes follow the dialect: UltraEdit `^1`/`^t`…,
    /// Unix `\1`…, Perl `$1`…; without regex the text is literal. Empty-match semantics
    /// differ by engine and are pinned by `test_replace_all_pins_each_engines_empty_match_semantics`:
    /// the Re engine's iterator replaces empty matches (except one immediately after a
    /// previous match's end), while the Fancy engine skips every empty match.
    pub fn replace_all(
        &self,
        text: &str,
        rep: &str,
        options: &SearchOptions,
    ) -> Result<(String, usize), SearchError> {
        if !options.use_regex {
            match self {
                Self::Re(re) => {
                    let mut count = 0;
                    let out = re.replace_all(text, |_: &Captures<'_>| {
                        count += 1;
                        rep.to_string()
                    });
                    Ok((out.into_owned(), count))
                }
                Self::Fancy(_) => {
                    let segments = self
                        .match_spans(text)?
                        .into_iter()
                        .map(|(s, e)| (s, e, rep.to_string()))
                        .collect();
                    Ok(splice(text, segments))
                }
            }
        } else {
            let rep = replacement_for(rep, options);
            match self {
                Self::Re(re) => {
                    let mut count = 0;
                    let out = re.replace_all(text, |caps: &Captures<'_>| {
                        count += 1;
                        RegexCaptures::Re(caps).expand(&rep)
                    });
                    Ok((out.into_owned(), count))
                }
                Self::Fancy(_) => Ok(splice(text, self.expanded_matches(text, &rep)?)),
            }
        }
    }

    /// The first match replaced once, if the whole `text` is exactly that match.
    /// 回傳取代後的文字；`None` 表示整段文字不是一個完整匹配。
    pub fn replace_if_whole_match(
        &self,
        text: &str,
        rep: &str,
        options: &SearchOptions,
    ) -> Result<Option<String>, SearchError> {
        if !options.use_regex {
            let Some((s, e)) = self.match_spans(text)?.into_iter().next() else {
                return Ok(None);
            };
            return Ok((s == 0 && e == text.len()).then(|| rep.to_string()));
        }
        let rep = replacement_for(rep, options);
        let Some((s, e, new)) = self.expanded_matches(text, &rep)?.into_iter().next() else {
            return Ok(None);
        };
        Ok((s == 0 && e == text.len()).then_some(new))
    }

    /// Every non-empty match with its replacement text (always literal):
    /// `(start byte, end byte, replacement)`, in document order.
    pub fn expanded_matches(
        &self,
        text: &str,
        rep: &str,
    ) -> Result<Vec<(usize, usize, String)>, SearchError> {
        let mut out = Vec::new();
        match self {
            Self::Re(re) => {
                for caps in re.captures_iter(text) {
                    let caps = RegexCaptures::Re(&caps);
                    if let Some((s, e)) = caps.full() {
                        out.push((s, e, caps.expand(rep)));
                    }
                }
            }
            Self::Fancy(re) => {
                // Like `find_iter`, this iterator repeats an error forever: stop at the first.
                for caps in re.captures_iter(text) {
                    let caps = caps.map_err(match_limit)?;
                    let caps = RegexCaptures::Fancy(&caps);
                    if let Some((s, e)) = caps.full() {
                        out.push((s, e, caps.expand(rep)));
                    }
                }
            }
        }
        Ok(out)
    }
}

/// A runtime failure of the fancy engine. Its compile errors are mapped in [`build_regex`].
fn match_limit(_: fancy_regex::Error) -> SearchError {
    SearchError::MatchLimit
}

/// 建構比對用之正規表達式物件。非正則查詢以字面比對（特殊字元全部逸出）。
pub fn build_regex(query: &str, options: &SearchOptions) -> Result<SearchRegex, SearchError> {
    if query.is_empty() {
        return Err(SearchError::EmptyQuery);
    }
    let pattern = if options.use_regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    let pattern = if options.use_regex && options.flavor == RegexFlavor::UltraEdit {
        translate_ultraedit_pattern(&pattern)
    } else {
        pattern
    };
    // UE 的 Unix 老語法 `\p` 代表 CR/LF；regex crate 的 `\p` 是 Unicode 屬性語法
    let pattern = if options.use_regex && options.flavor == RegexFlavor::Unix {
        translate_unix_pattern(&pattern)
    } else {
        pattern
    };
    // 全字比對：兩端都是文字字元時用 `\b`；任一端是非文字字元（如搜尋字面 `$picked`）
    // 時 `\b` 永不成立，改用環視邊界（需要 fancy-regex）。
    let mut needs_fancy =
        matches!(options.flavor, RegexFlavor::Perl | RegexFlavor::UltraEdit) && options.use_regex;
    let pattern_str = if options.whole_word {
        let wordish = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let edges_word = wordish(pattern.chars().next()) && wordish(pattern.chars().next_back());
        if edges_word {
            format!(r"\b(?:{pattern})\b")
        } else {
            needs_fancy = true;
            format!(r"(?<!\w)(?:{pattern})(?!\w)")
        }
    } else {
        pattern
    };

    match options.flavor {
        // Perl 與 UltraEdit 需要 regex crate 沒有的特性（環視、反向引用）；
        // 全字比對遇上非文字字元邊界時的環視邊界同樣需要
        _ if needs_fancy => {
            // fancy-regex 的 builder 沒有 multi_line/case_insensitive：用行內旗標
            let flags = if options.match_case { "(?m)" } else { "(?im)" };
            let re = fancy_regex::RegexBuilder::new(&format!("{flags}{pattern_str}"))
                .build()
                .map_err(|e| {
                    let msg = e.to_string();
                    if msg.contains("size limit") {
                        SearchError::PatternTooLarge
                    } else {
                        SearchError::InvalidRegex(msg)
                    }
                })?;
            Ok(SearchRegex::Fancy(re))
        }
        _ => {
            let re = RegexBuilder::new(&pattern_str)
                .case_insensitive(!options.match_case)
                .multi_line(true)
                .build()
                .map_err(|e| match e {
                    regex::Error::CompiledTooBig(_) => SearchError::PatternTooLarge,
                    other => SearchError::InvalidRegex(other.to_string()),
                })?;
            Ok(SearchRegex::Re(re))
        }
    }
}

/// 翻譯 UltraEdit 老語法成 Perl 正規表達式（搜尋串）。規則依 UltraEdit 官方文件
/// （wiki.ultraedit.com "Regular expressions"）：
/// `%` 行首、`$` 行尾、`?` 任一字元、`x*`＝x 至少一次＋任意多字元、
/// `x+`＝x 一或多次、`x++`＝x 零或多次、`[...]` 字元類（`[~...]` 為補集）、
/// `^t` 定位點、`^n` LF、`^r` CR、`^p` CR/LF、`^b` 換頁、
/// `^{A^}^{B^}`＝A 或 B、`^(...^)` 標記群組（取代串用 `^1`–`^9` 引用）、
/// `^` 逸出下一個正則字元（`^^` 為字面 `^`）。
pub fn translate_ultraedit_pattern(p: &str) -> String {
    let mut out = String::with_capacity(p.len() * 2);
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // UE 老語法中 `\` 是普通字元
            '\\' => out.push_str("\\\\"),
            '^' => match chars.next() {
                Some('t') => out.push_str(r"\t"),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('b') => out.push_str(r"\f"),
                Some('p') => out.push_str(r"\r?\n"),
                Some(d @ ('1'..='9')) => {
                    out.push('\\');
                    out.push(d);
                }
                // `^{A^}` 開啟一個或分支；緊跟的 `^{B^}` 之間補上 `|`
                Some('{') => out.push_str("(?:"),
                Some('}') => {
                    out.push(')');
                    if chars.peek() == Some(&'^') && chars.clone().nth(1) == Some('{') {
                        out.push('|');
                    }
                }
                Some('(') => out.push('('),
                Some(')') => out.push(')'),
                // `^` 逸出下一個正則字元：`^$` 為字面 `$`、`^^` 為字面 `^`；
                // 未支援的 UE 代碼（^s ^c …）以字面字元處理
                Some(other) => {
                    if "\\.[](){}*+?^$|/".contains(other) {
                        out.push_str(&escape_char(other));
                    } else {
                        out.push(other);
                    }
                }
                None => out.push_str(r"\^"),
            },
            '%' => out.push('^'),
            '$' => out.push('$'),
            '?' => out.push('.'),
            // 官方語義：前一字符（或字元集）至少一次＋任意多字元
            '*' => out.push_str(".*"),
            '+' => {
                // `++`＝前一字符零或多次；`+`＝一或多次
                if chars.peek() == Some(&'+') {
                    chars.next();
                    out.push('*');
                } else {
                    out.push('+');
                }
            }
            '[' => {
                out.push('[');
                // 補集記號：UE 用 [~...]，Perl 用 [^...]
                if chars.peek() == Some(&'~') {
                    out.push('^');
                    chars.next();
                }
                // 字元類內逐字複製到閉括號，`^t` 類代碼照樣翻譯
                while let Some(c) = chars.next() {
                    if c == ']' {
                        out.push(']');
                        break;
                    }
                    if c == '^' {
                        match chars.next() {
                            Some('t') => out.push_str(r"\t"),
                            Some('n') => out.push('\n'),
                            Some('r') => out.push('\r'),
                            Some('b') => out.push_str(r"\f"),
                            Some(other) => {
                                out.push('^');
                                out.push(other);
                            }
                            None => out.push('^'),
                        }
                    } else {
                        out.push(c);
                    }
                }
            }
            // Perl 的元字元在 UE 語法中是普通文字
            '.' | '(' | ')' | '{' | '}' | '|' => out.push_str(&escape_char(c)),
            c => out.push(c),
        }
    }
    out
}

/// 翻譯 UltraEdit 老語法的取代串成 Perl 捕獲展開串：`^1`–`^9` → `${1}`…`${9}`、
/// `^t`/`^n`/`^r`/`^p`/`^b` → 實際控制字元（展開語法不解析 `\t` 等轉義，
/// 必須輸出真實字元）、`^^` → `^`；其餘 `$` 在展開語法中本就是字面文字。
fn translate_ultraedit_replacement(rep: &str) -> String {
    let mut out = String::with_capacity(rep.len());
    let mut chars = rep.chars();
    while let Some(c) = chars.next() {
        match c {
            '^' => match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('b') => out.push('\u{000C}'),
                Some('p') => out.push_str("\r\n"),
                Some(d @ ('1'..='9')) => {
                    // 花括號包住引用：避免 `$2x` 被展開語法當成名為 "2x" 的組
                    out.push_str(&format!("${{{d}}}"));
                }
                Some('^') => out.push('^'),
                Some(other) => {
                    out.push('^');
                    out.push(other);
                }
                None => out.push('^'),
            },
            // 展開語法把 `$名稱` 當成捕獲引用，字面 `$` 必須寫成 `$$`
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out
}

/// 翻譯 Unix 老語法的取代串：`\1`–`\9` → `${1}`…`${9}`（UE 的 Unix 標記引用記號）、
/// `\t`/`\n`/`\r`/`\f` → 實際控制字元、`\\` → `\`；`$` 是普通文字（輸出成展開語法的 `$$`）。
fn translate_unix_replacement(rep: &str) -> String {
    let mut out = String::with_capacity(rep.len());
    let mut chars = rep.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(d @ ('1'..='9')) => {
                    out.push_str(&format!("${{{d}}}"));
                }
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('f') => out.push('\u{000C}'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out
}

/// Perl 取代串：把 `$數字` 規範成 `${數字}`（regex 展開語法會把 `$2x` 當成名為
/// "2x" 的組而展開為空）；`\t`/`\n`/`\r`/`\f` → 實際控制字元，其餘原樣保留。
fn translate_perl_replacement(rep: &str) -> String {
    let mut out = String::with_capacity(rep.len());
    let mut chars = rep.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('f') => out.push('\u{000C}'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '$' if chars.peek().is_some_and(|d| d.is_ascii_digit()) => {
                let mut digits = String::new();
                while let Some(d) = chars.peek() {
                    if d.is_ascii_digit() {
                        digits.push(*d);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push_str(&format!("${{{digits}}}"));
            }
            '$' => out.push('$'),
            c => out.push(c),
        }
    }
    out
}

/// 把取代串轉成對應方言的展開串（搜尋啟用正則時）：UltraEdit 用 `^1`、Unix 用
/// `\1`、Perl 用 `$1`（原生）。未啟用正則時一律字面。
fn replacement_for(rep: &str, options: &SearchOptions) -> String {
    if !options.use_regex {
        return rep.to_string();
    }
    match options.flavor {
        RegexFlavor::UltraEdit => translate_ultraedit_replacement(rep),
        RegexFlavor::Unix => translate_unix_replacement(rep),
        RegexFlavor::Perl => translate_perl_replacement(rep),
    }
}

fn escape_char(c: char) -> String {
    let mut s = String::with_capacity(2);
    s.push('\\');
    s.push(c);
    s
}

/// UE Unix 老語法的 `\p`（後面不是 `{` 時）代表 CR/LF；改寫成 `\r\n` 以免與
/// regex crate 的 Unicode 屬性語法衝突。
fn translate_unix_pattern(p: &str) -> String {
    if !p.contains(r"\p") {
        return p.to_string();
    }
    let mut out = String::with_capacity(p.len());
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'p') {
            chars.next();
            match chars.peek() {
                // `\p{Greek}` 等 Unicode 屬性照原樣保留
                Some('{') => out.push_str(r"\p"),
                _ => out.push_str(r"\r\n"),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A pattern that can only match by crossing a line break: it contains a literal newline, or
/// (as a regular expression) the `\n` escape, but not the literal text `\\n`. Line by line
/// such a pattern finds nothing, so it is matched on [`JoinedText`] instead.
///
/// Other expressions that also accept a line break (`\s`, `[^x]`, `\W`) deliberately stay
/// within a line: routing them through the joined copy would copy the whole document for
/// everyday patterns such as `a\s*=\s*b`.
pub fn pattern_may_span_lines(query: &str, use_regex: bool, flavor: RegexFlavor) -> bool {
    let bytes = query.as_bytes();
    if bytes.contains(&b'\n') {
        return true;
    }
    // UltraEdit 的 `^n` / `^p` / `^r` 與 Unix 的 `\p` 同樣可能跨行
    if use_regex && flavor == RegexFlavor::UltraEdit {
        let b = query.as_bytes();
        if b.windows(2).any(|w| w == b"^n" || w == b"^p" || w == b"^r") {
            return true;
        }
    }
    // Unix `\p` may span lines, but `\p{` (a `{` right after) is the regex crate's Unicode
    // property syntax; like translate_unix_pattern, such patterns stay line-oriented.
    if use_regex && flavor == RegexFlavor::Unix {
        let b = query.as_bytes();
        let mut i = 0usize;
        while i + 1 < b.len() {
            if b[i] == b'\\' && b[i + 1] == b'p' && b.get(i + 2) != Some(&b'{') {
                return true;
            }
            i += 1;
        }
    }
    // `n` right after a backslash that is not itself escaped
    use_regex
        && bytes.iter().enumerate().any(|(i, &c)| {
            c == b'n'
                && i > 0
                && bytes[i - 1] == b'\\'
                && bytes[..i - 1]
                    .iter()
                    .rev()
                    .take_while(|&&b| b == b'\\')
                    .count()
                    % 2
                    == 0
        })
}

/// 在行陣列中尋找下一個（或上一個）符合的位置（逐行比對，不跨行）。
///
/// Forward: the first match that starts at or after `from`. Backward: the last match that
/// ends at or before `from`. With `wrap`, a search that runs off its end continues from the
/// other end. Empty matches are skipped. [`find_in_spans`] keeps the same contract for
/// patterns that cross line breaks.
pub fn find_in_lines(
    ed: &EditorState,
    re: &SearchRegex,
    from: TextPosition,
    backward: bool,
    wrap: bool,
) -> Result<Option<(TextPosition, TextPosition)>, SearchError> {
    let n = ed.lines.len();
    if n == 0 {
        return Ok(None);
    }
    let last = from.line.min(n - 1);
    let found = |li: usize, (s, e): (usize, usize)| {
        Ok(Some((TextPosition::new(li, s), TextPosition::new(li, e))))
    };
    if !backward {
        for li in from.line..n {
            let min_col = if li == from.line { from.col } else { 0 };
            if let Some(span) = re
                .char_spans(&ed.lines[li])?
                .into_iter()
                .find(|&(s, _)| s >= min_col)
            {
                return found(li, span);
            }
        }
        if wrap {
            for li in 0..=last {
                if let Some(span) = re.char_spans(&ed.lines[li])?.into_iter().next() {
                    return found(li, span);
                }
            }
        }
    } else {
        for li in (0..=last).rev() {
            let max_col = if li == from.line {
                from.col
            } else {
                usize::MAX
            };
            // The regex engine cannot walk its matches backwards: keep the last one before the caret.
            if let Some(span) = re
                .char_spans(&ed.lines[li])?
                .into_iter()
                .filter(|&(_, e)| e <= max_col)
                .last()
            {
                return found(li, span);
            }
        }
        if wrap {
            for li in (last..n).rev() {
                if let Some(span) = re.char_spans(&ed.lines[li])?.into_iter().last() {
                    return found(li, span);
                }
            }
        }
    }
    Ok(None)
}

/// Matches per line for the live count; summing gives the document total.
pub fn count_matches_per_line(
    lines: &[String],
    re: &SearchRegex,
) -> Result<Vec<usize>, SearchError> {
    lines.iter().map(|line| re.count_non_empty(line)).collect()
}

/// Which match (1-based) the selection covers exactly, if any. `counts` holds one entry per
/// line, so only the selection's own line is scanned; the lines before it contribute their
/// cached counts.
pub fn selected_match_index(
    ed: &EditorState,
    counts: &[usize],
    re: Option<&SearchRegex>,
    s: TextPosition,
    e: TextPosition,
) -> Result<Option<usize>, SearchError> {
    let Some(re) = re else {
        return Ok(None);
    };
    if s.line != e.line || s == e || s.line >= counts.len() || s.line >= ed.lines.len() {
        return Ok(None);
    }
    let line = &ed.lines[s.line];
    let before: usize = counts[..s.line].iter().sum();
    let (sb, eb) = (char_to_byte(line, s.col), char_to_byte(line, e.col));
    for (rank, (ms, me)) in re.match_spans(line)?.into_iter().enumerate() {
        if ms == sb && me == eb {
            return Ok(Some(before + rank + 1));
        }
    }
    Ok(None)
}

/// The document as one text, its lines joined with `\n`.
///
/// Building it copies the whole document, so callers cache it by document version and
/// rebuild it only after an edit, instead of joining again for every key press or Find Next.
pub struct JoinedText {
    pub text: String,
    /// Byte offset where each line starts in `text`.
    pub line_starts: Vec<usize>,
}

impl JoinedText {
    pub fn new(lines: &[String]) -> Self {
        let mut text =
            String::with_capacity(lines.iter().map(String::len).sum::<usize>() + lines.len());
        let mut line_starts = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            line_starts.push(text.len());
            text.push_str(line);
        }
        Self { text, line_starts }
    }

    /// The byte offset of a position; `lines` supplies the character widths of its line.
    /// A column past the end of the line is the end of the line.
    pub fn pos_to_byte(&self, lines: &[String], p: TextPosition) -> usize {
        let Some(last) = lines.len().checked_sub(1) else {
            return 0;
        };
        let li = p.line.min(last);
        self.line_starts[li] + char_to_byte(&lines[li], p.col)
    }

    /// The position of a byte offset, clamped to the text. The line break itself belongs to
    /// the line it ends. `b` must be a character boundary, which every match edge is.
    pub fn byte_to_pos(&self, b: usize) -> TextPosition {
        let b = b.min(self.text.len());
        let li = self
            .line_starts
            .partition_point(|&s| s <= b)
            .saturating_sub(1);
        TextPosition::new(li, self.text[self.line_starts[li]..b].chars().count())
    }
}

/// Non-empty matches of a cross-line pattern in the joined text, as byte ranges in
/// document order. Alias of [`SearchRegex::match_spans`], named for the joined-text path.
pub fn text_match_spans(re: &SearchRegex, text: &str) -> Result<Vec<(usize, usize)>, SearchError> {
    re.match_spans(text)
}

/// Per-line counts of `spans`, each counted on the line where it starts. The result has
/// the same shape as [`count_matches_per_line`].
pub fn spans_per_line(joined: &JoinedText, spans: &[(usize, usize)]) -> Vec<usize> {
    let mut counts = vec![0usize; joined.line_starts.len()];
    for &(s, _) in spans {
        let li = joined
            .line_starts
            .partition_point(|&x| x <= s)
            .saturating_sub(1);
        counts[li] += 1;
    }
    counts
}

/// The same navigation contract as [`find_in_lines`], over sorted non-overlapping byte
/// ranges of a joined text. `from` is a byte offset in that text.
pub fn find_in_spans(
    spans: &[(usize, usize)],
    from: usize,
    backward: bool,
    wrap: bool,
) -> Option<(usize, usize)> {
    if backward {
        spans
            .partition_point(|(_, e)| *e <= from)
            .checked_sub(1)
            .map(|i| spans[i])
            .or_else(|| wrap.then(|| spans.last().copied()).flatten())
    } else {
        let first = spans.partition_point(|(s, _)| *s < from);
        spans
            .get(first)
            .copied()
            .or_else(|| wrap.then(|| spans.first().copied()).flatten())
    }
}

/// The 0-based rank of the span that is exactly `(start, end)`.
pub fn span_index(spans: &[(usize, usize)], start: usize, end: usize) -> Option<usize> {
    spans.binary_search(&(start, end)).ok()
}

/// Splices replacement segments into `text`: the untouched text before each match, then
/// its segment, then the tail. Returns the new text and the number of replacements.
fn splice(text: &str, segments: Vec<(usize, usize, String)>) -> (String, usize) {
    let count = segments.len();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for (s, e, seg) in segments {
        out.push_str(&text[last..s]);
        out.push_str(&seg);
        last = e;
    }
    out.push_str(&text[last..]);
    (out, count)
}

/// Replaces every match in `text` and returns the new text with the number of
/// replacements. Replacement codes follow the dialect ([`replacement_for`]). Alias of
/// [`SearchRegex::replace_all`]; kept as a free function for call-site symmetry with the
/// other public replace entry points.
pub fn replace_in_text(
    text: &str,
    re: &SearchRegex,
    rep: &str,
    options: &SearchOptions,
) -> Result<(String, usize), SearchError> {
    re.replace_all(text, rep, options)
}

/// [`replace_in_text`] applied to each line of `text` on its own, so `\s` or `[^x]` cannot match
/// a line break, as in the searches. Line terminators (`\n`, `\r\n`) are kept.
pub fn replace_in_each_line(
    text: &str,
    re: &SearchRegex,
    rep: &str,
    options: &SearchOptions,
) -> Result<(String, usize), SearchError> {
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    for full in text.split_inclusive('\n') {
        let line = full.strip_suffix('\n').unwrap_or(full);
        let line = line.strip_suffix('\r').unwrap_or(line);
        if re.is_match(line)? {
            let (new, n) = replace_in_text(line, re, rep, options)?;
            out.push_str(&new);
            count += n;
        } else {
            out.push_str(line);
        }
        out.push_str(&full[line.len()..]);
    }
    Ok((out, count))
}

/// Line breaks in `s` become separate lines: `\r\n` and a lone `\r` count as `\n`.
fn push_split_lines(out: &mut Vec<String>, s: &str) {
    if s.contains('\r') {
        out.extend(
            s.replace("\r\n", "\n")
                .replace('\r', "\n")
                .split('\n')
                .map(str::to_string),
        );
    } else {
        out.extend(s.split('\n').map(str::to_string));
    }
}

/// 全部取代（以行為單位），並維護書籤（取代文字含換行時，書籤隨行號位移）。
/// 只有 `lines` 範圍內的行會被取代；其餘行原樣保留（不複製）。
/// Every replacement is computed before `ed` changes, so an error leaves it untouched.
pub fn replace_all_lines(
    ed: &mut EditorState,
    re: &SearchRegex,
    rep: &str,
    options: &SearchOptions,
    lines: Range<usize>,
) -> Result<usize, SearchError> {
    let mut count = 0;
    let mut replaced = Vec::new();
    for li in lines.start..lines.end.min(ed.lines.len()) {
        let line = &ed.lines[li];
        if re.is_match(line)? {
            let (text, n) = replace_in_text(line, re, rep, options)?;
            count += n;
            replaced.push((li, text));
        }
    }
    let mut replaced = replaced.into_iter().peekable();
    let mut line_map = Vec::with_capacity(ed.lines.len());
    // Lines without a match are moved into the new vector, not copied.
    let old = std::mem::take(&mut ed.lines);
    let mut new_lines = Vec::with_capacity(old.len());
    for (li, line) in old.into_iter().enumerate() {
        line_map.push(new_lines.len());
        match replaced.next_if(|(at, _)| *at == li) {
            Some((_, text)) => push_split_lines(&mut new_lines, &text),
            None => new_lines.push(line),
        }
    }
    // Put the lines back before clamping: clamping against the emptied vector moved the caret to (0,0).
    ed.lines = new_lines;
    if count > 0 {
        // P1-11：書籤依新的行號重新對應
        ed.bookmarks = ed
            .bookmarks
            .iter()
            .filter_map(|&b| line_map.get(b).copied())
            .collect();
        ed.clamp_caret();
    }
    Ok(count)
}

/// 跨行全部取代：整份文字一次取代後重建行列表；書籤依每個取代點的淨行數位移。
/// 空匹配一律略過（與查找下一個一致）。
pub fn replace_all_multiline(
    ed: &mut EditorState,
    re: &SearchRegex,
    rep: &str,
    options: &SearchOptions,
) -> Result<usize, SearchError> {
    let joined = JoinedText::new(&ed.lines);
    let text = joined.text.as_str();
    let starts = &joined.line_starts;
    // Regex or literal mode generates its segments first; the splice below joins them.
    let segments = if options.use_regex {
        re.expanded_matches(text, &replacement_for(rep, options))?
    } else {
        re.match_spans(text)?
            .into_iter()
            .map(|(s, e)| (s, e, rep.to_string()))
            .collect::<Vec<_>>()
    };
    // Segments are CR-normalized before splicing so `\r` acts as a line break instead of
    // pairing with the following `\n` into a CRLF sequence.
    let segments: Vec<(usize, usize, String)> = segments
        .into_iter()
        .map(|(s, e, seg)| {
            let seg = if seg.contains('\r') {
                seg.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                seg
            };
            (s, e, seg)
        })
        .collect();
    // Each replacement: (first line, old line count, new line count), in document order
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    for (m_start, m_end, seg) in &segments {
        let old_lines = 1 + text[*m_start..*m_end].matches('\n').count();
        let new_lines = 1 + seg.matches('\n').count();
        let at_line = starts.partition_point(|&s| s <= *m_start).saturating_sub(1);
        spans.push((at_line, old_lines, new_lines));
    }
    let (out, count) = splice(text, segments);
    let mut new_lines = Vec::new();
    push_split_lines(&mut new_lines, &out);
    // Bookmarks after a replacement shift by its net line change; a bookmark inside a
    // multi-line match stays on the corresponding (clamped) line of the replacement.
    ed.bookmarks = ed
        .bookmarks
        .iter()
        .filter_map(|&b| {
            let mut shift = 0i64;
            for &(at, old, new) in &spans {
                if b >= at + old {
                    shift += new as i64 - old as i64;
                } else {
                    if b > at {
                        shift -= (b - at - (b - at).min(new - 1)) as i64;
                    }
                    break;
                }
            }
            let nb = b as i64 + shift;
            (nb >= 0 && (nb as usize) < new_lines.len()).then_some(nb as usize)
        })
        .collect();
    ed.lines = new_lines;
    ed.clamp_caret();
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(query: &str, use_regex: bool) -> SearchRegex {
        build_regex(query, &SearchOptions::new(true, false, use_regex)).unwrap()
    }

    fn compile_flavor(query: &str, flavor: RegexFlavor) -> SearchRegex {
        let mut opts = SearchOptions::new(true, false, true);
        opts.flavor = flavor;
        build_regex(query, &opts).unwrap()
    }

    fn rep_options(flavor: RegexFlavor) -> SearchOptions {
        let mut opts = SearchOptions::new(true, false, true);
        opts.flavor = flavor;
        opts
    }
    #[test]
    fn test_replace_all_pins_each_engines_empty_match_semantics() {
        // Pins the current Replace All empty-match semantics per engine: the Unix/Re engine
        // includes empty matches, while Perl and UltraEdit go through the Fancy engine and
        // exclude them. This round only pins the tests; the semantics stay untouched.
        let (text, n) = replace_in_text(
            "ac",
            &compile_flavor("a|b*", RegexFlavor::Unix),
            "-",
            &rep_options(RegexFlavor::Unix),
        )
        .unwrap();
        // "a" and the empty match at position 2 each become a "-"; the regex crate's
        // find_iter does not produce another empty match right after the previous match's
        // end, so the empty match at position 1 is skipped.
        assert_eq!((text.as_str(), n), ("-c-", 2));
        let (text, n) = replace_in_text(
            "ac",
            &compile_flavor("a|b*", RegexFlavor::Perl),
            "-",
            &rep_options(RegexFlavor::Perl),
        )
        .unwrap();
        // Only the non-empty match "a" counts; the empty matches of `b*` are skipped.
        assert_eq!((text.as_str(), n), ("-c", 1));
        // The UE `%` is the line-start anchor: it matches empty at position 0, and the
        // Fancy engine skips that empty match, so nothing is replaced.
        let (text, n) = replace_in_text(
            "ac",
            &compile_flavor("%", RegexFlavor::UltraEdit),
            "-",
            &rep_options(RegexFlavor::UltraEdit),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("ac", 0));
    }

    #[test]
    fn test_char_spans_counts_characters_and_skips_empty_matches() {
        // Byte spans converted incrementally to character columns: 中/文 each take 3 bytes
        // but 1 column, and the empty matches of `x*` are skipped.
        let re = compile("ab|x*", true);
        assert_eq!(re.char_spans("中ab文ab").unwrap(), vec![(1, 3), (4, 6)]);
        assert_eq!(re.char_spans("abc").unwrap(), vec![(0, 2)]);
        assert_eq!(re.char_spans("中文").unwrap(), Vec::new());
        // A 4-byte emoji also counts as one column.
        let re = compile("ab", false);
        assert_eq!(re.char_spans("😀ab").unwrap(), vec![(1, 3)]);
    }

    #[test]
    fn test_count_non_empty_skips_empty_matches() {
        // `x*` only produces empty matches: the count is 0 without allocating a Vec.
        let re = compile("x*", true);
        assert_eq!(re.count_non_empty("ab").unwrap(), 0);
        assert_eq!(re.count_non_empty("中文").unwrap(), 0);
        // The empty branch of `a|` is not counted; only the 3 non-empty "a"s count.
        let re = compile("a|", true);
        assert_eq!(re.count_non_empty("banana").unwrap(), 3);
        // The Fancy engine skips empty matches too.
        let re = compile_flavor(r"\B", RegexFlavor::Perl);
        assert_eq!(re.count_non_empty("ab").unwrap(), 0);
    }

    #[test]
    fn test_pattern_may_span_lines_keeps_unicode_properties_line_oriented() {
        // `\p{L}` is Unicode property syntax and needs no line joining: routing it through
        // a whole-document JoinedText copy would be wrong.
        assert!(!pattern_may_span_lines(r"\p{L}+", true, RegexFlavor::Unix));
        // The UE Unix legacy `\p` (not followed by `{`) means CR/LF and still spans lines.
        assert!(pattern_may_span_lines(r"a\pb", true, RegexFlavor::Unix));
        // Edge cases pinned as current behavior.
        assert!(pattern_may_span_lines(r"\p", true, RegexFlavor::Unix));
        assert!(!pattern_may_span_lines(r"\P{L}", true, RegexFlavor::Unix));
        assert!(pattern_may_span_lines(r"\p {L}", true, RegexFlavor::Unix));
        assert!(pattern_may_span_lines(r"\\p", true, RegexFlavor::Unix));
    }

    #[test]
    fn test_options_case_whole_word_and_regex() {
        let lines = vec![
            "Apple apple Application".to_string(),
            "an apple a day".to_string(),
        ];
        let counts = |query: &str, opts: &SearchOptions| {
            count_matches_per_line(&lines, &build_regex(query, opts).unwrap()).unwrap()
        };
        // Case-insensitive, "Apple" and "apple" on the first line, "apple" on the second.
        assert_eq!(
            counts("apple", &SearchOptions::new(false, false, false)),
            vec![2, 1]
        );
        assert_eq!(
            counts("apple", &SearchOptions::new(true, false, false)),
            vec![1, 1]
        );
        // "Application" starts with a capital A, so it only counts when case is ignored.
        assert_eq!(
            counts("app", &SearchOptions::new(true, false, false)),
            vec![1, 1]
        );
        assert_eq!(
            counts("app", &SearchOptions::new(false, false, false)),
            vec![3, 1]
        );
        // Whole words only.
        assert_eq!(
            counts("app", &SearchOptions::new(false, true, false)),
            vec![0, 0]
        );
        assert_eq!(
            counts("apple", &SearchOptions::new(true, true, false)),
            vec![1, 1]
        );
        // A literal query: the dot is plain text, so "axc" is left alone.
        let (text, n) = replace_in_text(
            "a.c axc",
            &compile("a.c", false),
            "-",
            &SearchOptions::new(true, false, false),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("- axc", 1));
        // Regular expressions, and the whole-word rule around an alternation.
        let code = vec![
            "Error: code 404 not found".to_string(),
            "Warning: code 500 error".to_string(),
        ];
        assert_eq!(
            count_matches_per_line(&code, &compile(r"code \d+", true)).unwrap(),
            vec![1, 1]
        );
        let word_alt = build_regex("a|bc", &SearchOptions::new(false, true, true)).unwrap();
        assert_eq!(
            count_matches_per_line(&["a bc abc x".to_string()], &word_alt).unwrap(),
            vec![2]
        );
    }

    #[test]
    fn test_errors_report_their_kind() {
        assert!(matches!(
            build_regex("", &SearchOptions::default()),
            Err(SearchError::EmptyQuery)
        ));
        assert!(matches!(
            build_regex("(", &SearchOptions::new(false, false, true)),
            Err(SearchError::InvalidRegex(_))
        ));
        // A literal query is never an invalid regular expression.
        assert!(build_regex("(", &SearchOptions::new(false, false, false)).is_ok());
    }

    #[test]
    fn test_hex_query_parse() {
        assert_eq!(parse_hex_query("48 65 6C 6C 6F").unwrap(), b"Hello");
        assert_eq!(parse_hex_query("48656C6C6F").unwrap(), b"Hello");
        assert_eq!(parse_hex_query("0x48 0x65").unwrap(), b"He");
        assert_eq!(parse_hex_query("").unwrap_err(), SearchError::EmptyHexQuery);
        // 位元組長度為偶數的多位元組字元曾因位元組切片落在字元中間而 panic
        assert_eq!(
            parse_hex_query("中文").unwrap_err(),
            SearchError::HexDigit('中')
        );
        assert_eq!(
            parse_hex_query("A中").unwrap_err(),
            SearchError::HexDigit('中')
        );
        assert_eq!(
            parse_hex_query("ABC").unwrap_err(),
            SearchError::OddHexLength
        );
        // from_str_radix 會接受正號，必須明確拒絕
        assert_eq!(
            parse_hex_query("+1").unwrap_err(),
            SearchError::HexDigit('+')
        );
    }

    #[test]
    fn test_unix_p_matches_crlf_and_spans_lines() {
        // Unix 老語法 `\p`＝CR/LF：翻譯後能對付 CRLF 文字，且會被判為跨行
        let re = compile_flavor(r"a\pb", RegexFlavor::Unix);
        assert_eq!(re.match_spans("a\r\nb a b").unwrap(), vec![(0, 4)]);
        assert!(pattern_may_span_lines(r"a\pb", true, RegexFlavor::Unix));
        // `\p{...}` 是 regex crate 的 Unicode 屬性語法，不受影響
        let re = compile_flavor(r"\p{L}+", RegexFlavor::Unix);
        assert_eq!(re.match_spans("abc 12").unwrap(), vec![(0, 3)]);
    }

    #[test]
    fn test_ue_replacement_line_break_codes() {
        // 取代串的 `^p`（CR/LF）`^t`（定位點）會拆行／插入實際字元
        let re = compile_flavor(",", RegexFlavor::UltraEdit);
        let (text, n) =
            replace_in_text("a,b", &re, "^p", &rep_options(RegexFlavor::UltraEdit)).unwrap();
        assert_eq!((text.as_str(), n), ("a\r\nb", 1));
        let (text, n) =
            replace_in_text("a,b", &re, "^t", &rep_options(RegexFlavor::UltraEdit)).unwrap();
        assert_eq!((text.as_str(), n), ("a\tb", 1));
        // 逐行全部取代路徑同樣支援 UE 代碼與標記引用
        let mut ed = EditorState::from_text("k=v k=v\nend");
        assert_eq!(
            replace_all_lines(
                &mut ed,
                &compile_flavor("^(k^)=^(v^)", RegexFlavor::UltraEdit),
                "^2:^t^1",
                &rep_options(RegexFlavor::UltraEdit),
                0..2
            )
            .unwrap(),
            2
        );
        assert_eq!(ed.lines, vec!["v:\tk v:\tk", "end"]);
    }

    #[test]
    fn test_perl_lazy_quantifiers_and_non_capturing_groups() {
        // 惰性量詞：`a.+?b` 在 "axxb ayyb" 各命中最短的 axxb／ayyb
        let re = compile_flavor(r"a.+?b", RegexFlavor::Perl);
        assert_eq!(
            re.match_spans("axxb ayyb").unwrap(),
            vec![(0, 4), (5, 9)],
            "惰性：不含後段"
        );
        // 貪婪版一路吃到底
        let re = compile_flavor(r"a.+b", RegexFlavor::Perl);
        assert_eq!(re.match_spans("axxb ayyb").unwrap(), vec![(0, 9)]);
        // 非捕捉群組不佔用標記編號：$1 是 c 群組
        let re = compile_flavor(r"(?:(?:ab))+=(c)", RegexFlavor::Perl);
        let (text, n) =
            replace_in_text("ababab=c", &re, "$1", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("c", 1));
        // fancy 引擎的語法錯誤同樣回報 InvalidRegex
        assert!(matches!(
            build_regex("a\\", &rep_options(RegexFlavor::Perl)),
            Err(SearchError::InvalidRegex(_))
        ));
    }

    #[test]
    fn test_pattern_may_span_lines() {
        assert!(
            pattern_may_span_lines("a\nb", false, RegexFlavor::Unix),
            "a literal newline, searched literally"
        );
        assert!(pattern_may_span_lines(r"a\nb", true, RegexFlavor::Unix));
        // The two characters `\n` searched literally, and a regex for a literal backslash and n.
        assert!(!pattern_may_span_lines(r"\n", false, RegexFlavor::Unix));
        assert!(!pattern_may_span_lines(r"a\\nb", true, RegexFlavor::Unix));
        assert!(
            pattern_may_span_lines(r"a\\\nb", true, RegexFlavor::Unix),
            "an escaped backslash, then the newline escape"
        );
        assert!(
            !pattern_may_span_lines(r"a\s*b", true, RegexFlavor::Unix),
            "whitespace classes stay within a line"
        );
        // UltraEdit 的 ^n 與 ^p 同樣跨行
        assert!(!pattern_may_span_lines(
            "a^tb",
            true,
            RegexFlavor::UltraEdit
        ));
        assert!(pattern_may_span_lines("a^nb", true, RegexFlavor::UltraEdit));
        assert!(pattern_may_span_lines("a^pb", true, RegexFlavor::UltraEdit));
        assert!(!pattern_may_span_lines("a^tb", true, RegexFlavor::Unix));
    }

    #[test]
    fn test_perl_flavor_lookaround_and_backreferences() {
        // 環視：regex crate 拒絕，fancy-regex 接受
        let opts = rep_options(RegexFlavor::Unix);
        assert!(build_regex(r"a(?=b)", &opts).is_err());
        let re = compile_flavor(r"a(?=b)", RegexFlavor::Perl);
        let ed = EditorState::from_text("ab ac ab");
        // Lookahead keeps `a` positions but the match stays `a` wide.
        assert_eq!(count_matches_per_line(&ed.lines, &re).unwrap(), vec![2]);
        let m = find_in_lines(&ed, &re, TextPosition::new(0, 0), false, false)
            .unwrap()
            .unwrap();
        assert_eq!(m, (TextPosition::new(0, 0), TextPosition::new(0, 1)));
        // 反向引用
        let re = compile_flavor(r"(ab)\1", RegexFlavor::Perl);
        let lines = vec!["abab xx ab".to_string()];
        assert_eq!(count_matches_per_line(&lines, &re).unwrap(), vec![1]);
    }

    #[test]
    fn test_dollar_picked_literal_in_all_flavors() {
        let lines = vec!["$picked $skipped x".to_string()];
        // UE 老語法的逸出字元是 `^`（`\` 是普通字元），字面 `$` 寫 `^$`
        let cases = [
            (RegexFlavor::Unix, r"\$picked"),
            (RegexFlavor::Perl, r"\$picked"),
            (RegexFlavor::UltraEdit, "^$picked"),
        ];
        for (flavor, query) in cases {
            let re = compile_flavor(query, flavor);
            assert_eq!(
                count_matches_per_line(&lines, &re).unwrap(),
                vec![1],
                "flavor {flavor:?}"
            );
        }
    }

    #[test]
    fn test_whole_word_handles_non_word_edges() {
        // UE 老語法 `*`＝前一字符＋任意多字元（官方語義）：`\$[^\s]*ed` 會跨過空白，
        // 這正是 UltraEdit 本身的行為；要量化字元集得用 `++`
        let line = "$($targets.Count) 个目录),  忽略: $($skipped";
        // UE 老語法：字面 `$` 寫 `^$`（`$` 是行尾錨點）
        assert_eq!(
            compile_flavor("^$[^\\s]*ed", RegexFlavor::UltraEdit)
                .match_spans(line)
                .unwrap(),
            vec![(0, 49)],
            "官方語義：`*`＝前一字符集一次＋任意多字元"
        );
        assert_eq!(
            compile_flavor("^$[^\\s]++ed", RegexFlavor::UltraEdit)
                .match_spans(line)
                .unwrap(),
            vec![(39, 49)],
            "`++`＝字符集零或多次，不跨空白"
        );
        // 搜尋字面 `$picked` 且開啟全字比對：`$` 不是文字字元，`\b` 邊界永不成立，
        // 必須退到環視邊界（`(?<!\w)…(?!\w)`）；`$skipped` 不應命中。
        let lines = vec!["a $picked, $picked $skipped".to_string()];
        for (flavor, query) in [
            (RegexFlavor::Unix, r"\$picked"),
            (RegexFlavor::Perl, r"\$picked"),
            (RegexFlavor::UltraEdit, "^$picked"),
        ] {
            let mut opts = SearchOptions::new(true, true, true);
            opts.flavor = flavor;
            let re = build_regex(query, &opts).unwrap();
            assert_eq!(
                count_matches_per_line(&lines, &re).unwrap(),
                vec![2],
                "flavor {flavor:?}"
            );
        }
        // 兩端是文字字元的全字比對行為不變（regex 引擎的 \b）
        let opts = SearchOptions::new(true, true, true);
        let re = build_regex("app", &opts).unwrap();
        assert_eq!(
            count_matches_per_line(&vec!["app apple app".to_string()], &re).unwrap(),
            vec![2]
        );
    }

    #[test]
    fn test_ultraedit_flavor_matches_like_ue() {
        // `?` 任一字元、`*` 任意多字元（`*` 連空白也吃，故整行是一個匹配）
        let re = compile_flavor("a?c*", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["abcxyz a.c".to_string()], &re).unwrap(),
            vec![1]
        );
        assert_eq!(
            count_matches_per_line(&vec!["abcx".to_string(), "a.c".to_string()], &re).unwrap(),
            vec![1, 1]
        );
        // `%` 行首錨點、`$` 行尾錨點
        let re = compile_flavor("%ab", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["xab ab".to_string()], &re).unwrap(),
            vec![0]
        );
        let re = compile_flavor("ab$", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["xab ab".to_string()], &re).unwrap(),
            vec![1]
        );
        // `^t` 定位點、`+` 前一元素多次
        let re = compile_flavor("a^t+c", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["a\t\tc".to_string()], &re).unwrap(),
            vec![1]
        );
        // `[~...]` 補集字元類
        let re = compile_flavor("[~0-9]+", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["ab12cd".to_string()], &re).unwrap(),
            vec![2]
        );
        // `^{...^}` 群組與 `^1` 反向引用
        let re = compile_flavor("^(ab^)^1", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["abab x".to_string()], &re).unwrap(),
            vec![1]
        );
        // Perl 語法的元字元在 UE 方言中是普通文字：`k=v` 的 `=`、`a.c` 的 `.` 都是字面
        let re = compile_flavor("a.c", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["a.c axc".to_string()], &re).unwrap(),
            vec![1]
        );
        // 翻譯後仍要能編譯：不支援的代碼當字面文字
        assert!(build_regex("^s", &rep_options(RegexFlavor::UltraEdit)).is_ok());
    }

    #[test]
    fn test_replacement_codes_follow_the_dialect() {
        // UE 老語法取代串：`^1`–`^9` → 標記群組、`^t` → 定位點；`$` 是普通文字
        let re = compile_flavor("^(a^)^(b^)", RegexFlavor::UltraEdit);
        let (text, n) = replace_in_text(
            "ab ab",
            &re,
            "^2^t^1$^x",
            &rep_options(RegexFlavor::UltraEdit),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("b\ta$^x b\ta$^x", 2));
        // UE：hello folks → folks hello（官方文件示例）
        let re = compile_flavor("^(h*o^) ^(f*s^)", RegexFlavor::UltraEdit);
        let (text, n) = replace_in_text(
            "hello folks",
            &re,
            "^2 ^1",
            &rep_options(RegexFlavor::UltraEdit),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("folks hello", 1));
        // Unix 老語法取代串：`\1`–`\9` → 標記群組
        let re = compile(r"(h.*o) (f.*s)", true);
        let (text, n) = replace_in_text(
            "hello folks",
            &re,
            r"\2 \1",
            &rep_options(RegexFlavor::Unix),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("folks hello", 1));
        // Perl 取代串：`$1` 原生展開
        let re = compile(r"(h.*o) (f.*s)", true);
        let (text, n) =
            replace_in_text("hello folks", &re, "$2 $1", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("folks hello", 1));
        // 未啟用正則時一律字面，不做任何展開
        let re = compile("k", false);
        let (text, n) =
            replace_in_text("kk", &re, "^1$2", &SearchOptions::new(true, false, false)).unwrap();
        assert_eq!((text.as_str(), n), ("^1$2^1$2", 2));
    }

    #[test]
    fn test_ultraedit_official_examples() {
        // 官方文件示例：`^{John^}^{Tom^}`＝John 或 Tom（相鄰的 `^{…^}` 之間是「或」）
        let re = compile_flavor("^{John^}^{Tom^} ^{Smith^}^{Jones^}", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["John Smith Tom Jones".to_string()], &re).unwrap(),
            vec![2]
        );
        // `^` 逸出：`^$` 為字面 `$`、`^.` 為字面 `.`
        let re = compile_flavor("^$^.", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["$. x".to_string()], &re).unwrap(),
            vec![1]
        );
        // 官方示例：t*t（t＋任意多字元＋t）命中最短的「tea t」不在行取向引擎內驗證貪婪，
        // 只驗證 t*t 能命中 test 與 tea time 的開頭
        let re = compile_flavor("t*t", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["test".to_string(), "tea time".to_string()], &re).unwrap(),
            vec![1, 1]
        );
        // m?n：man、men、min，但不含 moon
        let re = compile_flavor("m?n", RegexFlavor::UltraEdit);
        assert_eq!(
            count_matches_per_line(&vec!["man men min moon".to_string()], &re).unwrap(),
            vec![3]
        );
    }

    #[test]
    fn test_find_in_lines_wraps_and_respects_direction() {
        let ed = EditorState::from_text("foo bar\nbar foo\nfoo");
        let re = compile("foo", false);
        let m = find_in_lines(&ed, &re, TextPosition::new(0, 1), false, true)
            .unwrap()
            .unwrap();
        assert_eq!(m, (TextPosition::new(1, 4), TextPosition::new(1, 7)));
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(2, 3), false, true)
                .unwrap()
                .unwrap()
                .0,
            TextPosition::new(0, 0)
        );
        assert!(
            find_in_lines(&ed, &re, TextPosition::new(2, 3), false, false)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(1, 4), true, true)
                .unwrap()
                .unwrap()
                .0,
            TextPosition::new(0, 0)
        );
        // Without wrap: from the end of a match, and from inside one.
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(1, 4), true, false)
                .unwrap()
                .unwrap()
                .0,
            TextPosition::new(0, 0)
        );
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(1, 7), true, false)
                .unwrap()
                .unwrap()
                .0,
            TextPosition::new(1, 4)
        );
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(1, 5), true, false)
                .unwrap()
                .unwrap()
                .0,
            TextPosition::new(0, 0),
            "a match the caret is inside is not a previous match"
        );
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(0, 0), true, true)
                .unwrap()
                .unwrap()
                .0,
            TextPosition::new(2, 0)
        );
        // Columns are characters, not bytes: "中foo foo" matches at columns 1-4 and 5-8.
        let ed = EditorState::from_text("中foo foo");
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(0, 1), false, false)
                .unwrap()
                .unwrap(),
            (TextPosition::new(0, 1), TextPosition::new(0, 4))
        );
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(0, 2), false, false)
                .unwrap()
                .unwrap(),
            (TextPosition::new(0, 5), TextPosition::new(0, 8))
        );
        assert_eq!(
            find_in_lines(&ed, &re, TextPosition::new(0, 5), true, false)
                .unwrap()
                .unwrap(),
            (TextPosition::new(0, 1), TextPosition::new(0, 4))
        );
        // Empty matches are skipped.
        assert!(
            find_in_lines(
                &ed,
                &compile("x*", true),
                TextPosition::new(0, 0),
                false,
                true
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn test_selected_match_index_counts_characters() {
        let mut ed = EditorState::from_text("ab ab\n中ab");
        let re = compile("ab", false);
        let counts = count_matches_per_line(&ed.lines, &re).unwrap();
        assert_eq!(counts, vec![2, 1]);
        let current = |ed: &EditorState| {
            selected_match_index(
                ed,
                &counts,
                Some(&re),
                ed.selection.start(),
                ed.selection.end(),
            )
            .unwrap()
        };
        assert_eq!(current(&ed), None);
        // Columns are characters: the match after "中" starts at byte 3 but column 1.
        ed.select_range(TextPosition::new(1, 1), TextPosition::new(1, 3));
        assert_eq!(current(&ed), Some(3));
        ed.select_range(TextPosition::new(0, 5), TextPosition::new(0, 3));
        assert_eq!(current(&ed), Some(2));
        ed.select_range(TextPosition::new(0, 0), TextPosition::new(0, 1));
        assert_eq!(current(&ed), None);
        assert_eq!(
            selected_match_index(
                &ed,
                &counts,
                None,
                TextPosition::new(0, 0),
                TextPosition::new(0, 2)
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn test_replace_in_text_replacement_is_literal() {
        // 未啟用正則時，取代串一律字面
        let (text, n) = replace_in_text(
            "k1=v1 k2=v2",
            &compile(r"(k\d)=(v\d)", true),
            "$2:$1",
            &SearchOptions::new(true, false, false),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("$2:$1 $2:$1", 2));
        let (text, n) = replace_in_text(
            "k=v k=v",
            &compile("k=v", false),
            "$1",
            &SearchOptions::new(true, false, false),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("$1 $1", 2));
        let (text, n) = replace_in_text(
            "abc",
            &compile("zz", false),
            "x",
            &SearchOptions::new(true, false, false),
        )
        .unwrap();
        assert_eq!((text.as_str(), n), ("abc", 0));
    }

    #[test]
    fn test_replace_all_lines_keeps_bookmarks_and_untouched_lines() {
        let mut ed = EditorState::from_text("a\nb\na\nc");
        ed.bookmarks.insert(2);
        ed.bookmarks.insert(3);
        // 取代文字含換行：第 0 行變兩行，之後的書籤往後移一行
        assert_eq!(
            replace_all_lines(
                &mut ed,
                &compile("a", false),
                "x\ny",
                &SearchOptions::new(true, false, false),
                0..1
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["x", "y", "b", "a", "c"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
        // CR and CRLF in the replacement split like a newline.
        let mut ed = EditorState::from_text("k v");
        assert_eq!(
            replace_all_lines(
                &mut ed,
                &compile(" ", false),
                "a\r\nb\rc",
                &SearchOptions::new(true, false, false),
                0..1
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["ka", "b", "cv"]);
        // No match: the document and the caret stay as they are.
        let mut ed = EditorState::from_text("a\nb");
        ed.set_caret(1, 1);
        assert_eq!(
            replace_all_lines(
                &mut ed,
                &compile("zz", false),
                "x",
                &SearchOptions::new(true, false, false),
                0..2
            )
            .unwrap(),
            0
        );
        assert_eq!(ed.lines, vec!["a", "b"]);
        assert_eq!((ed.selection.head.line, ed.selection.head.col), (1, 1));
        // Zero-width matches are replaced: `^` prefixes every line.
        let mut ed = EditorState::from_text("a\nb");
        assert_eq!(
            replace_all_lines(
                &mut ed,
                &compile("^", true),
                "> ",
                &rep_options(RegexFlavor::Unix),
                0..2
            )
            .unwrap(),
            2
        );
        assert_eq!(ed.lines, vec!["> a", "> b"]);
        // A successful replacement keeps the caret where it was instead of jumping to (0,0).
        let mut ed = EditorState::from_text("foo\nbar\nfoo baz");
        ed.set_caret(2, 5);
        assert_eq!(
            replace_all_lines(
                &mut ed,
                &compile("foo", false),
                "qux",
                &SearchOptions::new(true, false, false),
                0..3
            )
            .unwrap(),
            2
        );
        assert_eq!(ed.lines, vec!["qux", "bar", "qux baz"]);
        assert_eq!((ed.selection.head.line, ed.selection.head.col), (2, 5));
    }

    #[test]
    fn test_joined_text_converts_cjk_columns() {
        let lines = vec!["中文ab".to_string(), "x".to_string()];
        let joined = JoinedText::new(&lines);
        assert_eq!(joined.text, "中文ab\nx");
        assert_eq!(joined.line_starts, vec![0, 9]);
        // 中 and 文 take three bytes each but one column.
        assert_eq!(joined.pos_to_byte(&lines, TextPosition::new(0, 2)), 6);
        assert_eq!(joined.byte_to_pos(6), TextPosition::new(0, 2));
        assert_eq!(joined.byte_to_pos(3), TextPosition::new(0, 1));
        // The line break belongs to the line it ends; positions past the end clamp.
        assert_eq!(joined.byte_to_pos(8), TextPosition::new(0, 4));
        assert_eq!(joined.pos_to_byte(&lines, TextPosition::new(1, 9)), 10);
        assert_eq!(
            joined.pos_to_byte(&[], TextPosition::new(0, 0)),
            0,
            "no lines: no panic"
        );
    }

    #[test]
    fn test_cross_line_matches_navigate_like_line_matches() {
        let lines = vec![
            "foo bar".to_string(),
            "bar foo".to_string(),
            "end".to_string(),
        ];
        let joined = JoinedText::new(&lines);
        let re = compile(r"bar\nbar", true);
        let spans = text_match_spans(&re, &joined.text).unwrap();
        // "bar\nbar" is 7 bytes: byte 4 to byte 11.
        assert_eq!(spans, vec![(4, 11)]);
        // Each match counts on the line where it starts.
        assert_eq!(spans_per_line(&joined, &spans), vec![1, 0, 0]);
        assert_eq!(joined.byte_to_pos(4), TextPosition::new(0, 4));
        assert_eq!(joined.byte_to_pos(11), TextPosition::new(1, 3));
        assert_eq!(joined.pos_to_byte(&lines, TextPosition::new(1, 3)), 11);
        // Forward: a match starting at the caret counts as the next one.
        assert_eq!(find_in_spans(&spans, 0, false, false), Some((4, 11)));
        assert_eq!(find_in_spans(&spans, 4, false, false), Some((4, 11)));
        assert_eq!(find_in_spans(&spans, 5, false, false), None);
        assert_eq!(
            find_in_spans(&spans, 5, false, true),
            Some((4, 11)),
            "wraps to the first"
        );
        // Backward: a match ending at the caret counts as the previous one.
        assert_eq!(find_in_spans(&spans, 11, true, false), Some((4, 11)));
        assert_eq!(find_in_spans(&spans, 10, true, false), None);
        assert_eq!(
            find_in_spans(&spans, 10, true, true),
            Some((4, 11)),
            "wraps to the last"
        );
        assert_eq!(find_in_spans(&[], 0, false, true), None);
        // The rank of the match a selection covers exactly.
        assert_eq!(span_index(&spans, 4, 11), Some(0));
        assert_eq!(span_index(&spans, 4, 10), None);
    }

    #[test]
    fn test_alternation_with_a_line_break_finds_every_branch() {
        // Line by line, `a\nb|b` still has results: the lone `b`s. The first line engine
        // result used to end the search there, so Find Next landed on line 1 and skipped the
        // cross-line match that starts earlier, at the top of the document.
        let ed = EditorState::from_text("a\nb\nb");
        let re = compile(r"a\nb|b", true);
        assert_eq!(
            count_matches_per_line(&ed.lines, &re).unwrap(),
            vec![0, 1, 1]
        );
        let joined = JoinedText::new(&ed.lines);
        let spans = text_match_spans(&re, &joined.text).unwrap();
        assert_eq!(spans, vec![(0, 3), (4, 5)]);
        assert_eq!(joined.byte_to_pos(spans[0].0), TextPosition::new(0, 0));
        assert_eq!(joined.byte_to_pos(spans[0].1), TextPosition::new(1, 1));
        // Each match counts on the line where it starts.
        assert_eq!(spans_per_line(&joined, &spans), vec![1, 0, 1]);
        assert_eq!(span_index(&spans, 4, 5), Some(1));
    }

    #[test]
    fn test_replace_all_multiline_normalizes_segment_cr_before_splicing() {
        // Replacement segments are CR-normalized before splicing: `\r` must act as a line
        // break, not join with the following `\n` into a CRLF pair.
        let mut ed = EditorState::from_text("x\ny\nz");
        ed.bookmarks.insert(2);
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile(r"x\ny", true),
                r"\r",
                &rep_options(RegexFlavor::Unix)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["", "", "z"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn test_replace_all_multiline_and_bookmarks() {
        let mut ed = EditorState::from_text("a\nXX\nXX\nb\nXX");
        ed.bookmarks.insert(1);
        ed.bookmarks.insert(4);
        // 兩行合併為一行：後方書籤上移一行，前面的書籤不動；剩餘單獨 XX 不符合
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile(r"XX\nXX", true),
                "M",
                &rep_options(RegexFlavor::Unix)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["a", "M", "b", "XX"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![1, 3]);
        // The replacement splits like a newline (literal text, CRLF included).
        let mut ed = EditorState::from_text("a k1\nv1 b\nend");
        ed.bookmarks.insert(2);
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile(r"(k\d)\n(v\d)", true),
                "W\r\nZ",
                &rep_options(RegexFlavor::Unix)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["a W", "Z b", "end"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![2]);
        // Nothing to replace leaves the text as it is.
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile("zz", false),
                "x",
                &SearchOptions::new(true, false, false)
            )
            .unwrap(),
            0
        );
        assert_eq!(ed.lines, vec!["a W", "Z b", "end"]);
        // A bookmark inside a three-line match stays on the replacement's line, not the line before it;
        // a bookmark after it moves up by the net change, and the caret keeps its line when it can.
        let mut ed = EditorState::from_text("a\nX\nX\nX\nb");
        ed.bookmarks.insert(2);
        ed.bookmarks.insert(4);
        ed.set_caret(4, 1);
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile(r"X\nX\nX", true),
                "M",
                &rep_options(RegexFlavor::Unix)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["a", "M", "b"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
        // Inside a match that shrinks from three lines to two: the bookmark keeps its offset up to the last new line.
        let mut ed = EditorState::from_text("X\nX\nX\nz");
        ed.bookmarks.insert(1);
        ed.bookmarks.insert(2);
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile(r"X\nX\nX", true),
                "P\nQ",
                &rep_options(RegexFlavor::Unix)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["P", "Q", "z"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![1]);
    }

    /// 方言全特性表：每個語法元素一列（模式、受測文字、預期非空匹配位元組區間）。
    /// 新增產生器條目時應同步在此加列，保持「用到的都有測」。
    #[test]
    fn test_all_group_references_and_escape_codes() {
        // 九個標記群組的引用：每個方言都要能取到第 3 與第 9 群
        let haystack = "1x2x3x4x5x6x7x8x9";
        let pattern9_unix = r"(\d)x(\d)x(\d)x(\d)x(\d)x(\d)x(\d)x(\d)x(\d)";
        let pattern9_ue = "^(1^)x^(2^)x^(3^)x^(4^)x^(5^)x^(6^)x^(7^)x^(8^)x^(9^)";
        let pattern9_perl = r"(\d)x(\d)x(\d)x(\d)x(\d)x(\d)x(\d)x(\d)x(\d)";
        let re = compile_flavor(pattern9_unix, RegexFlavor::Unix);
        let (text, n) =
            replace_in_text(haystack, &re, r"\9-\3", &rep_options(RegexFlavor::Unix)).unwrap();
        assert_eq!((text.as_str(), n), ("9-3", 1));
        let re = compile_flavor(pattern9_ue, RegexFlavor::UltraEdit);
        let (text, n) =
            replace_in_text(haystack, &re, "^9-^3", &rep_options(RegexFlavor::UltraEdit)).unwrap();
        assert_eq!((text.as_str(), n), ("9-3", 1));
        let re = compile_flavor(pattern9_perl, RegexFlavor::Perl);
        let (text, n) =
            replace_in_text(haystack, &re, "$9-$3", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("9-3", 1));
        // 產生器承諾的轉義碼：Unix 與 Perl 的 `\t` `\r\n` `\f`
        let re = compile_flavor(",", RegexFlavor::Unix);
        let (text, n) =
            replace_in_text("a,b", &re, r"\t", &rep_options(RegexFlavor::Unix)).unwrap();
        assert_eq!((text.as_str(), n), ("a\tb", 1));
        let (text, n) =
            replace_in_text("a,b", &re, r"\r\n", &rep_options(RegexFlavor::Unix)).unwrap();
        assert_eq!((text.as_str(), n), ("a\r\nb", 1));
        let (text, n) =
            replace_in_text("a,b", &re, r"\f", &rep_options(RegexFlavor::Unix)).unwrap();
        assert_eq!((text.as_str(), n), ("a\u{000C}b", 1));
        let re = compile_flavor(",", RegexFlavor::Perl);
        let (text, n) =
            replace_in_text("a,b", &re, r"\t", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("a\tb", 1));
        let (text, n) =
            replace_in_text("a,b", &re, r"\r\n", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("a\r\nb", 1));
        // 緊連字母的引用不會被吞（$2x ≠ 名為 "2x" 的組）
        let re = compile_flavor(r"(\d)x(\d)", RegexFlavor::Perl);
        let (text, n) =
            replace_in_text("1x2", &re, "$2x$1", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("2x1", 1));
    }

    #[test]
    fn test_unix_flavor_full_feature_table() {
        let cases: &[(&str, &str, &[(usize, usize)])] = &[
            ("^ab", "abab", &[(0, 2)]),
            ("ab$", "abab", &[(2, 4)]),
            ("a.c", "abc a c", &[(0, 3), (4, 7)]),
            ("ab*c", "ac abc abbc", &[(0, 2), (3, 6), (7, 11)]),
            ("ab+c", "abbc abc", &[(0, 4), (5, 8)]),
            ("[abc]+", "abcd", &[(0, 3)]),
            ("[^a]+", "a12", &[(1, 3)]),
            ("a|b", "ab", &[(0, 1), (1, 2)]),
            (r"\d+", "a12b", &[(1, 3)]),
            (r"\D+", "12ab", &[(2, 4)]),
            (r"\w+", "a b", &[(0, 1), (2, 3)]),
            (r"\W", "a b", &[(1, 2)]),
            (r"\s", "a b", &[(1, 2)]),
            (r"\S+", "a b", &[(0, 1), (2, 3)]),
            (r"\t", "a\tb", &[(1, 2)]),
            (r"\n", "a\nb", &[(1, 2)]),
            (r"\r", "a\rb", &[(1, 2)]),
            (r"\f", "a\u{000C}b", &[(1, 2)]),
            (r"\v", "a\u{000B}b", &[(1, 2)]),
            // `\p`＝CR/LF（UE Unix 老語法）
            (r"a\pb", "a\r\nb", &[(0, 4)]),
        ];
        for (pattern, haystack, want) in cases {
            assert_eq!(
                compile_flavor(pattern, RegexFlavor::Unix)
                    .match_spans(haystack)
                    .unwrap(),
                *want,
                "pattern {pattern:?} on {haystack:?}"
            );
        }
        // 取代串：`\1`–`\9` 標記引用；字面 `$` 不受影響
        let re = compile_flavor(r"(\d)x(\d)", RegexFlavor::Unix);
        let (text, n) =
            replace_in_text("1x2 3x4", &re, r"\2x\1 $$", &rep_options(RegexFlavor::Unix)).unwrap();
        assert_eq!((text.as_str(), n), ("2x1 $$ 4x3 $$", 2));
    }

    #[test]
    fn test_ultraedit_flavor_full_feature_table() {
        let cases: &[(&str, &str, &[(usize, usize)])] = &[
            // UE 老語法中 `\` 是普通字元；逸出字元是 `^`
            ("^$", "a$b", &[(1, 2)]),
            ("^^", "a^b", &[(1, 2)]),
            ("^.", "a.b", &[(1, 2)]),
            ("^*", "a*b", &[(1, 2)]),
            ("^+", "a+b", &[(1, 2)]),
            // `^(…^)` 標記群組（單獨的 `^(`/`^)` 是群組開閉符，不成則不編譯）
            ("^(a^)b^1", "aba", &[(0, 3)]),
            ("%ab", "abab", &[(0, 2)]),
            ("ab$", "abab", &[(2, 4)]),
            ("a?c", "abc a c", &[(0, 3), (4, 7)]),
            // `x*`＝x 至少一次＋任意多字元（官方語義，貪婪到行尾前最後一個可能點）
            ("t*t", "test", &[(0, 4)]),
            ("te+st", "teest", &[(0, 5)]),
            ("te++st", "tst test", &[(0, 3), (4, 8)]),
            ("[abc]+", "abcd", &[(0, 3)]),
            ("[~a]", "ab", &[(1, 2)]),
            // `^{A^}^{B^}`＝A 或 B
            // `^{ab^}^{cd^}`＝或運算：分別命中 ab 與 cd
            ("^{ab^}^{cd^}", "abcd ef", &[(0, 2), (2, 4)]),
            // `^(…^)` 標記群組＋`^1` 反向引用
            ("^(a^)b^1", "aba", &[(0, 3)]),
            ("^t", "a\tb", &[(1, 2)]),
            ("^n", "a\nb", &[(1, 2)]),
            ("^r", "a\rb", &[(1, 2)]),
            ("^p", "a\r\nb", &[(1, 3)]),
            ("^b", "a\u{000C}b", &[(1, 2)]),
            ("a.c", "a.c axc", &[(0, 3)]),
        ];
        for (pattern, haystack, want) in cases {
            assert_eq!(
                compile_flavor(pattern, RegexFlavor::UltraEdit)
                    .match_spans(haystack)
                    .unwrap(),
                *want,
                "pattern {pattern:?} on {haystack:?}"
            );
        }
        // 取代串：`^1`/`^2` 標記引用、`^t`/`^p`/`^r`/`^n` 控制碼、`^^` 字面 ^
        // （UE 老語法的 `\` 是普通字元，不用 \d；此處以字面數字示範）
        let re = compile_flavor("^(1^)x^(2^)", RegexFlavor::UltraEdit);
        let (text, n) =
            replace_in_text("1x2", &re, "^2x^1^^", &rep_options(RegexFlavor::UltraEdit)).unwrap();
        assert_eq!((text.as_str(), n), ("2x1^", 1));
        let re = compile_flavor(",", RegexFlavor::UltraEdit);
        let (text, n) =
            replace_in_text("a,b", &re, "^p", &rep_options(RegexFlavor::UltraEdit)).unwrap();
        assert_eq!((text.as_str(), n), ("a\r\nb", 1));
        let (text, n) =
            replace_in_text("a,b", &re, "^r^t^n", &rep_options(RegexFlavor::UltraEdit)).unwrap();
        assert_eq!((text.as_str(), n), ("a\r\t\nb", 1));
    }

    #[test]
    fn test_literal_dollar_and_backslash_in_replacements() {
        for flavor in [RegexFlavor::Unix, RegexFlavor::UltraEdit] {
            let re = compile_flavor("cost", flavor);
            let (text, n) =
                replace_in_text("cost", &re, "$price ${x} $1", &rep_options(flavor)).unwrap();
            assert_eq!((text.as_str(), n), ("$price ${x} $1", 1), "{flavor:?}");
        }
        let re = compile_flavor("/", RegexFlavor::Unix);
        let (text, _) =
            replace_in_text("a/b", &re, r"\\", &rep_options(RegexFlavor::Unix)).unwrap();
        assert_eq!(text, r"a\b");
    }

    #[test]
    fn test_replace_in_each_line_keeps_line_breaks() {
        let opts = rep_options(RegexFlavor::Unix);
        let re = compile_flavor(r"\s+$", RegexFlavor::Unix);
        assert_eq!(
            replace_in_each_line("a  \r\n\r\n\tb \n\nc ", &re, "", &opts).unwrap(),
            ("a\r\n\r\n\tb\n\nc".to_string(), 3)
        );
    }

    #[test]
    fn test_perl_flavor_full_feature_table() {
        let cases: &[(&str, &str, &[(usize, usize)])] = &[
            ("^a", "aa", &[(0, 1)]),
            ("a$", "aa", &[(1, 2)]),
            (".", "ab", &[(0, 1), (1, 2)]),
            ("a*c", "aac abc", &[(0, 3), (6, 7)]),
            ("a*?c", "aac abc", &[(0, 3), (6, 7)]),
            ("a+b", "ab ab", &[(0, 2), (3, 5)]),
            ("a+?b", "aab", &[(0, 3)]),
            ("ab?", "a ab", &[(0, 1), (2, 4)]),
            // `??` 只作用於 b 且偏好零次：首匹配是 "a"
            ("ab??", "ab", &[(0, 1)]),
            ("a{2}", "aaa", &[(0, 2)]),
            ("a{2,}", "aaa", &[(0, 3)]),
            ("a{1,2}", "aaa", &[(0, 2), (2, 3)]),
            ("[ab]+", "abc", &[(0, 2)]),
            ("[^a]+", "ba", &[(0, 1)]),
            ("(a)b", "ab", &[(0, 2)]),
            ("(?:ab)+", "abab", &[(0, 4)]),
            ("a|b", "ab", &[(0, 1), (1, 2)]),
            (r"\bab", "a ab", &[(2, 4)]),
            // `\B` 是零寬斷言（命中 a|b 之間），空匹配被過濾後不回傳區間
            (r"\B", "ab", &[]),
            ("a(?=b)", "ab ac", &[(0, 1)]),
            ("a(?!b)", "ab ac", &[(3, 4)]),
            ("(?<=a)b", "ab", &[(1, 2)]),
            ("(?<!a)b", "b cb", &[(0, 1), (3, 4)]),
            (r"\d+", "a12b", &[(1, 3)]),
            (r"\D+", "12ab", &[(2, 4)]),
            (r"\w+", "a b", &[(0, 1), (2, 3)]),
            (r"\W", "a b", &[(1, 2)]),
            (r"\s", "a b", &[(1, 2)]),
            (r"\S+", "a b", &[(0, 1), (2, 3)]),
            (r"\t", "a\tb", &[(1, 2)]),
            (r"\n", "a\nb", &[(1, 2)]),
            (r"\r", "a\rb", &[(1, 2)]),
        ];
        for (pattern, haystack, want) in cases {
            assert_eq!(
                compile_flavor(pattern, RegexFlavor::Perl)
                    .match_spans(haystack)
                    .unwrap(),
                *want,
                "pattern {pattern:?} on {haystack:?}"
            );
        }
        // 取代串：`$1`/`$2` 原生展開；字面 `$` 寫 `$$`
        let re = compile_flavor(r"(\d)x(\d)", RegexFlavor::Perl);
        let (text, n) =
            replace_in_text("1x2", &re, "$2x$1$$", &rep_options(RegexFlavor::Perl)).unwrap();
        assert_eq!((text.as_str(), n), ("2x1$", 1));
        // 跨行取代路徑（Perl 方言＋標記引用）
        let mut ed = EditorState::from_text("k1\nv1\nend");
        ed.bookmarks.insert(2);
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile_flavor(r"(k\d)\n(v\d)", RegexFlavor::Perl),
                "$2:$1",
                &rep_options(RegexFlavor::Perl)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["v1:k1", "end"]);
        assert_eq!(ed.bookmarks.iter().copied().collect::<Vec<_>>(), vec![1]);
        // 跨行取代路徑（UE 方言：^p 跨行、^1 引用）
        let mut ed = EditorState::from_text("k2\nv2\nend");
        assert_eq!(
            replace_all_multiline(
                &mut ed,
                &compile_flavor("^(k2^)^p^(v2^)", RegexFlavor::UltraEdit),
                "^2:^1",
                &rep_options(RegexFlavor::UltraEdit)
            )
            .unwrap(),
            1
        );
        assert_eq!(ed.lines, vec!["v2:k2", "end"]);
    }
    /// A Perl-dialect pattern the backtracking engine gives up on: every method reports
    /// `MatchLimit` instead of looping on the error or treating it as "no match".
    fn backtrack_limited() -> SearchRegex {
        SearchRegex::Fancy(
            fancy_regex::RegexBuilder::new(r"(?=a)a+b")
                .backtrack_limit(1)
                .build()
                .unwrap(),
        )
    }

    #[test]
    fn test_match_limit_is_reported_by_every_search_entry_point() {
        let re = backtrack_limited();
        let text = "aaaa";
        let opts = rep_options(RegexFlavor::Perl);
        let limit = SearchError::MatchLimit;
        assert_eq!(re.is_match(text), Err(limit.clone()));
        assert_eq!(re.match_spans(text), Err(limit.clone()));
        assert_eq!(re.count_non_empty(text), Err(limit.clone()));
        assert_eq!(re.char_spans(text), Err(limit.clone()));
        assert_eq!(re.expanded_matches(text, "x"), Err(limit));
        assert!(re.replace_all(text, "x", &opts).is_err());
        assert!(re.replace_if_whole_match(text, "x", &opts).is_err());
        let literal = SearchOptions::new(true, false, false);
        assert!(re.replace_all(text, "x", &literal).is_err());
        assert!(re.replace_if_whole_match(text, "x", &literal).is_err());
        let ed = EditorState::from_text("aaaa");
        assert!(find_in_lines(&ed, &re, TextPosition::default(), false, true).is_err());
        assert!(count_matches_per_line(&ed.lines, &re).is_err());
        assert!(text_match_spans(&re, text).is_err());
        let counts = [0];
        let (s, e) = (TextPosition::new(0, 0), TextPosition::new(0, 2));
        assert!(selected_match_index(&ed, &counts, Some(&re), s, e).is_err());
    }

    #[test]
    fn test_replace_all_leaves_the_editor_untouched_on_match_limit() {
        let re = backtrack_limited();
        let opts = rep_options(RegexFlavor::Perl);
        // The first line has no `a`, so only a later line fails: nothing may change.
        let mut ed = EditorState::from_text(
            "zzz
aaaa
zzz",
        );
        ed.bookmarks = [2].into();
        ed.select_range(TextPosition::new(2, 1), TextPosition::new(2, 2));
        let (lines, bookmarks, selection) = (ed.lines.clone(), ed.bookmarks.clone(), ed.selection);
        let all = 0..ed.lines.len();
        assert_eq!(
            replace_all_lines(
                &mut ed, &re, "x
y", &opts, all
            ),
            Err(SearchError::MatchLimit)
        );
        assert_eq!(
            replace_all_multiline(
                &mut ed, &re, "x
y", &opts
            ),
            Err(SearchError::MatchLimit)
        );
        assert_eq!(
            (ed.lines, ed.bookmarks, ed.selection),
            (lines, bookmarks, selection)
        );
    }

    #[test]
    fn test_perl_dialect_reports_catastrophic_backtracking_through_build_regex() {
        // The default backtrack limit stops a nested quantifier on a non-matching line
        // quickly with an error instead of hanging the editor.
        let re = compile_flavor(r"((?=a)a+)+b", RegexFlavor::Perl);
        assert_eq!(
            re.match_spans(&"a".repeat(40)),
            Err(SearchError::MatchLimit)
        );
    }
}
