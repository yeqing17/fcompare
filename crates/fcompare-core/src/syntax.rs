//! Lightweight, dependency-free single-line syntax highlighting for the text diff view.
//!
//! Tokenizers are stateless per line: they never touch the filesystem and always
//! produce a contiguous, non-overlapping partition of `0..line.len()` on UTF-8
//! character boundaries (or an empty vector for plain text / empty input).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyntaxLanguage {
    PlainText,
    Rust,
    Python,
    JavaScript,
    C,
    Cpp,
    CSharp,
    Java,
    Go,
    Toml,
    Json,
    Xml,
    Css,
    Sql,
    Shell,
    Yaml,
    Ini,
}

impl SyntaxLanguage {
    pub const ALL: [Self; 17] = [
        Self::PlainText,
        Self::Rust,
        Self::Python,
        Self::JavaScript,
        Self::C,
        Self::Cpp,
        Self::CSharp,
        Self::Java,
        Self::Go,
        Self::Toml,
        Self::Json,
        Self::Xml,
        Self::Css,
        Self::Sql,
        Self::Shell,
        Self::Yaml,
        Self::Ini,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::PlainText => "plain",
            Self::Rust => "rust",
            Self::Python => "python",
            Self::JavaScript => "javascript",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::CSharp => "csharp",
            Self::Java => "java",
            Self::Go => "go",
            Self::Toml => "toml",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Css => "css",
            Self::Sql => "sql",
            Self::Shell => "shell",
            Self::Yaml => "yaml",
            Self::Ini => "ini",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PlainText => "纯文本",
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::JavaScript => "JavaScript / TypeScript",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Java => "Java",
            Self::Go => "Go",
            Self::Toml => "TOML",
            Self::Json => "JSON",
            Self::Xml => "HTML / XML",
            Self::Css => "CSS",
            Self::Sql => "SQL",
            Self::Shell => "Shell",
            Self::Yaml => "YAML",
            Self::Ini => "INI / 配置文件",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        let key = value.trim().to_ascii_lowercase();
        Some(match key.as_str() {
            "plain" | "text" | "txt" | "plain-text" | "plaintext" => Self::PlainText,
            "rust" | "rs" => Self::Rust,
            "python" | "py" | "pyi" => Self::Python,
            "javascript" | "js" | "typescript" | "ts" | "jsx" | "tsx" => Self::JavaScript,
            "c" | "h" => Self::C,
            "cpp" | "c++" | "cc" | "cxx" => Self::Cpp,
            "csharp" | "c#" | "cs" => Self::CSharp,
            "java" => Self::Java,
            "go" | "golang" => Self::Go,
            "toml" => Self::Toml,
            "json" | "jsonl" => Self::Json,
            "xml" | "html" | "htm" => Self::Xml,
            "css" => Self::Css,
            "sql" => Self::Sql,
            "shell" | "sh" | "bash" | "zsh" => Self::Shell,
            "yaml" | "yml" => Self::Yaml,
            "ini" | "cfg" | "conf" => Self::Ini,
            _ => return None,
        })
    }

    /// Detects a language from a file path or bare filename using its extension.
    pub fn detect(path_or_name: &str) -> Self {
        let base = path_or_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(path_or_name)
            .trim();
        let Some((stem, ext)) = base.rsplit_once('.') else {
            return Self::PlainText;
        };
        if stem.is_empty() {
            return Self::PlainText;
        }
        Self::from_name(&ext.to_ascii_lowercase()).unwrap_or(Self::PlainText)
    }

    /// Resolves a session language setting (`"auto"` or a name/alias) given input paths.
    pub fn resolve_setting(setting: &str, left_path: &str, right_path: &str) -> Self {
        if setting.trim().eq_ignore_ascii_case("auto") || setting.trim().is_empty() {
            let from_left = Self::detect(left_path);
            if from_left != Self::PlainText {
                from_left
            } else {
                Self::detect(right_path)
            }
        } else {
            Self::from_name(setting).unwrap_or_else(|| Self::detect(left_path))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    String,
    Number,
    Comment,
    Type,
    Function,
    Preprocessor,
    Constant,
}

/// Hex RGB foreground color for a token kind, tuned for dark/light diff backgrounds.
/// Returns `None` for [`TokenKind::Plain`] so callers use the row's normal text color.
pub fn token_color_hex(kind: TokenKind, dark: bool) -> Option<u32> {
    match kind {
        TokenKind::Plain => None,
        TokenKind::Keyword => Some(if dark { 0x7aa2f7 } else { 0x1d4ed8 }),
        TokenKind::String => Some(if dark { 0x9ece6a } else { 0x15803d }),
        TokenKind::Number => Some(if dark { 0xe0af68 } else { 0xb45309 }),
        TokenKind::Comment => Some(if dark { 0x7a88b5 } else { 0x6b7280 }),
        TokenKind::Type => Some(if dark { 0x2ac3de } else { 0x0e7490 }),
        TokenKind::Function => Some(if dark { 0xbb9af7 } else { 0x7e22ce }),
        TokenKind::Preprocessor => Some(if dark { 0xf7768e } else { 0xbe123c }),
        TokenKind::Constant => Some(if dark { 0xff9e64 } else { 0xc2410c }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxToken {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

struct RawSpan {
    start: usize,
    end: usize,
    kind: TokenKind,
}

fn push_raw(spans: &mut Vec<RawSpan>, start: usize, end: usize, kind: TokenKind) {
    if end <= start {
        return;
    }
    if kind != TokenKind::Plain
        && let Some(last) = spans.last_mut()
        && last.kind == kind
        && last.end == start
    {
        last.end = end;
        return;
    }
    spans.push(RawSpan { start, end, kind });
}

fn finalize_spans(line: &str, spans: Vec<RawSpan>) -> Vec<SyntaxToken> {
    if line.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<SyntaxToken> = Vec::new();
    let mut cursor = 0_usize;
    for span in spans {
        let start = span.start.min(line.len());
        let end = span.end.min(line.len());
        if start < cursor || !line.is_char_boundary(start) || !line.is_char_boundary(end) {
            continue;
        }
        if start > cursor {
            out.push(SyntaxToken {
                start: cursor,
                end: start,
                kind: TokenKind::Plain,
            });
        }
        out.push(SyntaxToken {
            start,
            end,
            kind: span.kind,
        });
        cursor = end;
    }
    if cursor < line.len() {
        out.push(SyntaxToken {
            start: cursor,
            end: line.len(),
            kind: TokenKind::Plain,
        });
    }
    let mut merged: Vec<SyntaxToken> = Vec::with_capacity(out.len());
    for token in out {
        if let Some(last) = merged.last_mut()
            && last.kind == token.kind
            && last.end == token.start
        {
            last.end = token.end;
        } else {
            merged.push(token);
        }
    }
    merged
}

/// Intersects precomputed `tokens` of `line` with `[start, end)` and returns
/// `(slice_start, slice_end, kind)` byte ranges covering `[start, end)` on UTF-8
/// character boundaries. Unmapped gaps fall back to `TokenKind::Plain`.
pub fn tokens_in_range(
    line: &str,
    tokens: &[SyntaxToken],
    start: usize,
    end: usize,
) -> Vec<(usize, usize, TokenKind)> {
    let start = start.min(line.len());
    let end = end.min(line.len()).max(start);
    if start >= end {
        return Vec::new();
    }
    if !line.is_char_boundary(start) || !line.is_char_boundary(end) {
        return vec![(start, end, TokenKind::Plain)];
    }
    let mut bounds = vec![start, end];
    for token in tokens {
        if token.start > start && token.start < end {
            bounds.push(token.start);
        }
        if token.end > start && token.end < end {
            bounds.push(token.end);
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut out: Vec<(usize, usize, TokenKind)> = Vec::new();
    for pair in bounds.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if !line.is_char_boundary(a) || !line.is_char_boundary(b) {
            continue;
        }
        let kind = tokens
            .iter()
            .find(|t| t.start <= a && t.end >= b)
            .map(|t| t.kind)
            .unwrap_or(TokenKind::Plain);
        out.push((a, b, kind));
    }
    // Guarantee coverage of [start, end) even if non-boundary cuts were skipped.
    if out.is_empty()
        || out.first().map(|p| p.0) != Some(start)
        || out.last().map(|p| p.1) != Some(end)
    {
        let mut covered: Vec<(usize, usize, TokenKind)> = Vec::new();
        let mut cursor = start;
        for piece in &out {
            if piece.0 > cursor {
                covered.push((cursor, piece.0, TokenKind::Plain));
            }
            covered.push(*piece);
            cursor = piece.1;
        }
        if cursor < end {
            covered.push((cursor, end, TokenKind::Plain));
        }
        return covered;
    }
    out
}

struct LangSpec {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    strings: &'static [&'static str],
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    constants: &'static [&'static str],
    ci_keywords: bool,
    c_preprocessor: bool,
    rust_attr: bool,
    json_keys: bool,
}

const C_STRINGS: &[&str] = &["\"", "'"];
const SLASH_COMMENT: &[&str] = &["//"];
const HASH_COMMENT: &[&str] = &["#"];
const NO_WORDS: &[&str] = &[];

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "static", "struct", "super", "trait", "type", "unsafe", "use", "where", "while",
];
const RUST_TYPES: &[&str] = &[
    "bool", "char", "str", "String", "usize", "u8", "u16", "u32", "u64", "u128", "isize", "i8",
    "i16", "i32", "i64", "i128", "f32", "f64", "Vec", "Option", "Result", "Box", "Self",
];
const RUST_CONSTS: &[&str] = &["true", "false", "Some", "None", "Ok", "Err", "self"];

const PY_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
    "yield",
];
const PY_CONSTS: &[&str] = &["True", "False", "None"];
const PY_TYPES: &[&str] = &[
    "int", "str", "float", "bool", "bytes", "list", "dict", "set", "tuple", "object",
];

const JS_KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "throw",
    "try",
    "type",
    "typeof",
    "var",
    "void",
    "while",
    "yield",
    "implements",
    "readonly",
];
const JS_CONSTS: &[&str] = &["true", "false", "null", "undefined", "this", "NaN"];
const JS_TYPES: &[&str] = &["string", "number", "boolean", "any", "unknown", "never"];

const C_KEYWORDS: &[&str] = &[
    "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern", "for",
    "goto", "if", "inline", "register", "restrict", "return", "sizeof", "static", "struct",
    "switch", "typedef", "union", "volatile", "while",
];
const CPP_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "extern",
    "for",
    "goto",
    "if",
    "inline",
    "register",
    "return",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "volatile",
    "while",
    "namespace",
    "using",
    "class",
    "public",
    "private",
    "protected",
    "virtual",
    "override",
    "template",
    "typename",
    "new",
    "delete",
    "this",
    "operator",
    "friend",
    "constexpr",
    "nullptr",
];
const C_TYPES: &[&str] = &[
    "int", "long", "short", "char", "float", "double", "void", "signed", "unsigned", "size_t",
    "uint8_t", "uint16_t", "uint32_t", "uint64_t",
];
const C_CONSTS: &[&str] = &["NULL", "true", "false"];

const CSHARP_KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "async",
    "await",
    "base",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "event",
    "finally",
    "for",
    "foreach",
    "if",
    "interface",
    "internal",
    "is",
    "lock",
    "namespace",
    "new",
    "override",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "return",
    "sealed",
    "static",
    "struct",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "using",
    "var",
    "virtual",
    "void",
    "while",
    "yield",
];
const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "for",
    "if",
    "implements",
    "import",
    "instanceof",
    "interface",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "volatile",
    "while",
    "var",
    "record",
];
const GO_KEYWORDS: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];
const GO_TYPES: &[&str] = &[
    "bool", "byte", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64",
    "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr",
];
const GO_CONSTS: &[&str] = &["true", "false", "nil", "iota"];

const SQL_KEYWORDS: &[&str] = &[
    "select",
    "from",
    "where",
    "and",
    "or",
    "not",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "table",
    "alter",
    "drop",
    "join",
    "inner",
    "left",
    "right",
    "outer",
    "on",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "as",
    "distinct",
    "union",
    "all",
    "case",
    "when",
    "then",
    "else",
    "end",
    "primary",
    "key",
    "foreign",
    "references",
    "index",
    "view",
];
const SQL_CONSTS: &[&str] = &["true", "false", "null"];

fn lang_spec(lang: SyntaxLanguage) -> Option<LangSpec> {
    let base = match lang {
        SyntaxLanguage::PlainText | SyntaxLanguage::Xml => return None,
        SyntaxLanguage::Rust => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: C_STRINGS,
            keywords: RUST_KEYWORDS,
            types: RUST_TYPES,
            constants: RUST_CONSTS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: true,
            json_keys: false,
        },
        SyntaxLanguage::Python => LangSpec {
            line_comments: HASH_COMMENT,
            block_comment: None,
            strings: &["\"\"\"", "'''", "\"", "'"],
            keywords: PY_KEYWORDS,
            types: PY_TYPES,
            constants: PY_CONSTS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::JavaScript => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: &["\"", "'", "`"],
            keywords: JS_KEYWORDS,
            types: JS_TYPES,
            constants: JS_CONSTS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::C => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: C_STRINGS,
            keywords: C_KEYWORDS,
            types: C_TYPES,
            constants: C_CONSTS,
            ci_keywords: false,
            c_preprocessor: true,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Cpp => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: C_STRINGS,
            keywords: CPP_KEYWORDS,
            types: C_TYPES,
            constants: &["NULL", "true", "false", "nullptr"],
            ci_keywords: false,
            c_preprocessor: true,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::CSharp => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: C_STRINGS,
            keywords: CSHARP_KEYWORDS,
            types: &[
                "int", "long", "short", "byte", "char", "float", "double", "decimal", "bool",
                "string", "object",
            ],
            constants: &["true", "false", "null"],
            ci_keywords: false,
            c_preprocessor: true,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Java => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: C_STRINGS,
            keywords: JAVA_KEYWORDS,
            types: &[
                "int", "long", "short", "byte", "char", "float", "double", "boolean", "void",
                "String", "Integer", "Boolean", "List", "Map", "Set",
            ],
            constants: &["true", "false", "null"],
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Go => LangSpec {
            line_comments: SLASH_COMMENT,
            block_comment: Some(("/*", "*/")),
            strings: &["\"", "`", "'"],
            keywords: GO_KEYWORDS,
            types: GO_TYPES,
            constants: GO_CONSTS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Toml => LangSpec {
            line_comments: HASH_COMMENT,
            block_comment: None,
            strings: C_STRINGS,
            keywords: NO_WORDS,
            types: NO_WORDS,
            constants: &["true", "false"],
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Json => LangSpec {
            line_comments: NO_WORDS,
            block_comment: None,
            strings: &["\""],
            keywords: NO_WORDS,
            types: NO_WORDS,
            constants: &["true", "false", "null"],
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: true,
        },
        SyntaxLanguage::Css => LangSpec {
            line_comments: NO_WORDS,
            block_comment: Some(("/*", "*/")),
            strings: C_STRINGS,
            keywords: NO_WORDS,
            types: NO_WORDS,
            constants: NO_WORDS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Sql => LangSpec {
            line_comments: &["--"],
            block_comment: Some(("/*", "*/")),
            strings: &["'", "\""],
            keywords: SQL_KEYWORDS,
            types: &[
                "int",
                "integer",
                "varchar",
                "text",
                "date",
                "timestamp",
                "boolean",
            ],
            constants: SQL_CONSTS,
            ci_keywords: true,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Shell => LangSpec {
            line_comments: HASH_COMMENT,
            block_comment: None,
            strings: C_STRINGS,
            keywords: &[
                "if", "then", "else", "elif", "fi", "for", "while", "in", "do", "done", "case",
                "esac", "function", "return", "export", "local", "echo",
            ],
            types: NO_WORDS,
            constants: NO_WORDS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Yaml => LangSpec {
            line_comments: HASH_COMMENT,
            block_comment: None,
            strings: C_STRINGS,
            keywords: NO_WORDS,
            types: NO_WORDS,
            constants: &["true", "false", "null", "yes", "no", "~"],
            ci_keywords: true,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
        SyntaxLanguage::Ini => LangSpec {
            line_comments: &["#", ";"],
            block_comment: None,
            strings: C_STRINGS,
            keywords: NO_WORDS,
            types: NO_WORDS,
            constants: NO_WORDS,
            ci_keywords: false,
            c_preprocessor: false,
            rust_attr: false,
            json_keys: false,
        },
    };
    Some(base)
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic() || (c as u32) >= 0x80
}

fn is_ident_char(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

fn word_in(word: &str, list: &[&str], ci: bool) -> bool {
    if ci {
        list.iter().any(|item| item.eq_ignore_ascii_case(word))
    } else {
        list.contains(&word)
    }
}

/// Highlights one line into a contiguous partition of `line`.
pub fn highlight_line(line: &str, lang: SyntaxLanguage) -> Vec<SyntaxToken> {
    if line.is_empty() || lang == SyntaxLanguage::PlainText {
        return Vec::new();
    }
    if lang == SyntaxLanguage::Xml {
        return highlight_markup_line(line);
    }
    let Some(spec) = lang_spec(lang) else {
        return Vec::new();
    };
    let bytes = line.as_bytes();
    let len = line.len();

    // Preprocessor / Rust outer attributes (#![...], #[...], or C #include).
    let mut leading: Option<(usize, usize, TokenKind)> = None;
    if spec.c_preprocessor || spec.rust_attr {
        let trimmed_start = line.len() - line.trim_start().len();
        if bytes.get(trimmed_start) == Some(&b'#') {
            let after_hash = line[trimmed_start + 1..].trim_start();
            if spec.rust_attr && after_hash.starts_with('[') {
                let close = line[trimmed_start..]
                    .find(']')
                    .map(|rel| trimmed_start + rel + 1)
                    .unwrap_or(len);
                return finalize_spans(
                    line,
                    vec![RawSpan {
                        start: trimmed_start,
                        end: close,
                        kind: TokenKind::Preprocessor,
                    }],
                );
            } else if spec.c_preprocessor {
                let word_end = after_hash
                    .find(|c: char| !c.is_ascii_alphabetic())
                    .unwrap_or(after_hash.len());
                let word = &after_hash[..word_end];
                if matches!(
                    word,
                    "include"
                        | "define"
                        | "ifdef"
                        | "ifndef"
                        | "endif"
                        | "if"
                        | "elif"
                        | "else"
                        | "undef"
                        | "pragma"
                        | "error"
                        | "warning"
                        | "import"
                ) {
                    let ws_len = line[trimmed_start + 1..].len()
                        - line[trimmed_start + 1..].trim_start().len();
                    let ws_end = trimmed_start + 1 + ws_len;
                    leading = Some((trimmed_start, ws_end + word_end, TokenKind::Preprocessor));
                }
            }
        }
    }

    scan_code_line(line, &spec, leading)
}

fn scan_code_line(
    line: &str,
    spec: &LangSpec,
    leading: Option<(usize, usize, TokenKind)>,
) -> Vec<SyntaxToken> {
    let len = line.len();
    let mut i = leading.map(|l| l.1).unwrap_or(0);
    let mut spans: Vec<RawSpan> = Vec::new();
    if let Some((s, e, k)) = leading {
        spans.push(RawSpan {
            start: s,
            end: e,
            kind: k,
        });
    }

    'outer: while i < len {
        let rest = &line[i..];

        // Line comments (highest priority outside strings).
        for lc in spec.line_comments {
            if rest.starts_with(lc) {
                push_raw(&mut spans, i, len, TokenKind::Comment);
                break 'outer;
            }
        }
        // Block comments (single-line span; unclosed runs to EOL).
        if let Some((open, close)) = spec.block_comment
            && rest.starts_with(open)
        {
            let after_open = i + open.len();
            let end = line[after_open..]
                .find(close)
                .map(|rel| after_open + rel + close.len())
                .unwrap_or(len);
            push_raw(&mut spans, i, end, TokenKind::Comment);
            i = end;
            continue;
        }
        // Strings (longest delimiter first).
        let mut matched_str = false;
        for delim in spec.strings {
            if rest.starts_with(delim) {
                let multi = delim.len() > 1;
                let after_open = i + delim.len();
                let bytes = line.as_bytes();
                let mut j = after_open;
                let mut closed_end = len;
                while j < len {
                    if bytes[j] == b'\\' && !multi {
                        j = (j + 2).min(len);
                        continue;
                    }
                    if line[j..].starts_with(delim) {
                        closed_end = j + delim.len();
                        break;
                    }
                    // Advance one UTF-8 char safely.
                    let ch_len = line[j..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    j += ch_len;
                }
                push_raw(&mut spans, i, closed_end, TokenKind::String);
                i = closed_end;
                matched_str = true;
                break;
            }
        }
        if matched_str {
            continue;
        }

        let ch = rest.chars().next().unwrap_or(' ');
        if ch.is_ascii_digit() {
            let mut j = i;
            let mut it = line[i..].char_indices().map(|(o, c)| (i + o, c));
            if let Some((start, first)) = it.next() {
                j = start + first.len_utf8();
            }
            for (pos, c) in it {
                if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
                    j = pos + c.len_utf8();
                } else {
                    break;
                }
            }
            push_raw(&mut spans, i, j, TokenKind::Number);
            i = j;
            continue;
        }

        if is_ident_start(ch) {
            let start = i;
            let mut j = i + ch.len_utf8();
            for c in line[j..].chars() {
                if is_ident_char(c) {
                    j += c.len_utf8();
                } else {
                    break;
                }
            }
            let word = &line[start..j];
            // JSON property key: string followed by `:` — handled separately in string branch?
            // For non-JSON languages check keyword/type/constant/function tables.
            let kind = if word_in(word, spec.keywords, spec.ci_keywords) {
                Some(TokenKind::Keyword)
            } else if word_in(word, spec.types, spec.ci_keywords) {
                Some(TokenKind::Type)
            } else if word_in(word, spec.constants, spec.ci_keywords) {
                Some(TokenKind::Constant)
            } else {
                // Function call / definition: next non-space char is '('
                let after = line[j..].trim_start();
                if after.starts_with('(') {
                    Some(TokenKind::Function)
                } else {
                    None
                }
            };
            if let Some(kind) = kind {
                push_raw(&mut spans, start, j, kind);
            }
            i = j;
            continue;
        }

        i += ch.len_utf8();
    }

    if spec.json_keys {
        // Mark `"key":` string tokens as Type for visual distinction from string values.
        for idx in 0..spans.len() {
            if spans[idx].kind != TokenKind::String {
                continue;
            }
            let after = line[spans[idx].end..].trim_start();
            if after.starts_with(':') {
                spans[idx].kind = TokenKind::Type;
            }
        }
    }
    finalize_spans(line, spans)
}

fn highlight_markup_line(line: &str) -> Vec<SyntaxToken> {
    let len = line.len();
    let mut spans: Vec<RawSpan> = Vec::new();
    let mut i = 0_usize;
    while i < len {
        let rest = &line[i..];
        if rest.starts_with("<!--") {
            let end = line[i + 4..]
                .find("-->")
                .map(|rel| i + 4 + rel + 3)
                .unwrap_or(len);
            push_raw(&mut spans, i, end, TokenKind::Comment);
            i = end;
            continue;
        }
        if rest.starts_with('<') {
            let close = line[i..].find('>').map(|rel| i + rel + 1).unwrap_or(len);
            // Inside tag: tag name as Type, attributes as Keyword, strings as String.
            let tag_slice = &line[i..close];
            push_raw(&mut spans, i, i + 1, TokenKind::Plain);
            let after_lt = if tag_slice.starts_with("</") {
                i + 2
            } else {
                i + 1
            };
            let name_end = after_lt
                + tag_slice[after_lt - i..]
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != ':' && c != '!')
                    .unwrap_or(tag_slice.len() - (after_lt - i));
            push_raw(
                &mut spans,
                after_lt,
                name_end.max(after_lt).min(close),
                TokenKind::Type,
            );
            let mut j = name_end.max(after_lt).min(close);
            while j < close {
                let ch = line[j..].chars().next().unwrap_or(' ');
                if ch == '"' || ch == '\'' {
                    let mut k = j + 1;
                    while k < close {
                        let c2 = line[k..].chars().next().unwrap_or(' ');
                        k += c2.len_utf8();
                        if c2 == ch {
                            break;
                        }
                    }
                    push_raw(&mut spans, j, k.min(close), TokenKind::String);
                    j = k;
                    continue;
                }
                if is_ident_start(ch) {
                    let s = j;
                    let mut k = j + ch.len_utf8();
                    for c2 in line[k..].chars() {
                        if is_ident_char(c2) || c2 == '-' || c2 == ':' {
                            k += c2.len_utf8();
                        } else {
                            break;
                        }
                    }
                    push_raw(&mut spans, s, k, TokenKind::Keyword);
                    j = k;
                    continue;
                }
                j += ch.len_utf8();
            }
            i = close;
            continue;
        }
        i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    finalize_spans(line, spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token_at(line: &str, tokens: &[SyntaxToken], needle: &str) -> TokenKind {
        let pos = line.find(needle).expect("needle present");
        let end = pos + needle.len();
        tokens
            .iter()
            .find(|t| t.start <= pos && t.end >= end)
            .map(|t| t.kind)
            .expect("token covers needle")
    }

    fn assert_partition(line: &str, lang: SyntaxLanguage) {
        let tokens = highlight_line(line, lang);
        if line.is_empty() || lang == SyntaxLanguage::PlainText {
            assert!(tokens.is_empty());
            return;
        }
        let mut cursor = 0;
        for t in &tokens {
            assert_eq!(t.start, cursor, "tokens contiguous for {lang:?}");
            assert!(t.end > t.start);
            assert!(line.is_char_boundary(t.start) && line.is_char_boundary(t.end));
            cursor = t.end;
        }
        assert_eq!(cursor, line.len(), "tokens cover whole line for {lang:?}");
    }

    #[test]
    fn language_detection_aliases_and_auto_resolution() {
        assert_eq!(SyntaxLanguage::detect("src/main.RS"), SyntaxLanguage::Rust);
        assert_eq!(
            SyntaxLanguage::detect(r"F:\repo\app\view.tsx"),
            SyntaxLanguage::JavaScript
        );
        assert_eq!(SyntaxLanguage::detect("Cargo.toml"), SyntaxLanguage::Toml);
        assert_eq!(
            SyntaxLanguage::detect("notes.txt"),
            SyntaxLanguage::PlainText
        );
        assert_eq!(SyntaxLanguage::detect(".bashrc"), SyntaxLanguage::PlainText);
        assert_eq!(
            SyntaxLanguage::from_name("C#"),
            Some(SyntaxLanguage::CSharp)
        );
        assert_eq!(
            SyntaxLanguage::from_name("YAML"),
            Some(SyntaxLanguage::Yaml)
        );
        assert_eq!(SyntaxLanguage::from_name("unknown-lang"), None);
        assert_eq!(SyntaxLanguage::ALL.len(), 17);
        for lang in SyntaxLanguage::ALL {
            assert_eq!(SyntaxLanguage::from_name(lang.name()), Some(lang));
            assert!(!lang.label().is_empty());
            if lang != SyntaxLanguage::PlainText {
                assert_eq!(
                    SyntaxLanguage::detect(&format!("file.{}", lang.name())),
                    lang
                );
            }
        }
        assert_eq!(
            SyntaxLanguage::resolve_setting("auto", "notes.txt", "lib.rs"),
            SyntaxLanguage::Rust
        );
        assert_eq!(
            SyntaxLanguage::resolve_setting("python", "lib.rs", "b.rs"),
            SyntaxLanguage::Python
        );
        assert_eq!(
            SyntaxLanguage::resolve_setting("auto", "a.txt", "b.txt"),
            SyntaxLanguage::PlainText
        );
    }

    #[test]
    fn tokenization_partitions_tricky_unicode_and_unterminated_lines() {
        let samples = [
            "fn main() { let s = \"未闭合 \\\" 字符串; // 注释",
            "    let r = r#\"raw\"#; #[derive(Debug)]",
            "let x = 你好_变量(\"#不是注释\"); /* 多字节 /* 嵌套? */ 尾",
            "\"\"\"doc \"\"\" # comment",
            "#include <stdio.h> /* tail */",
            "<div class=\"card\" data-id=\"1\"><span>你好</span></div><!-- 注释 -->",
            "SELECT id, name FROM users WHERE active = TRUE -- 过滤",
            "key: \"value # not comment\" # real comment",
            "x",
        ];
        for lang in SyntaxLanguage::ALL {
            for sample in samples {
                assert_partition(sample, lang);
                assert_partition("", lang);
            }
        }
    }

    #[test]
    fn rust_python_json_and_shell_tokens_are_classified() {
        let rust = "pub fn main() { let n: usize = 42; let s = \"hi\"; // 注释 }";
        let rt = highlight_line(rust, SyntaxLanguage::Rust);
        assert_eq!(token_at(rust, &rt, "pub"), TokenKind::Keyword);
        assert_eq!(token_at(rust, &rt, "main"), TokenKind::Function);
        assert_eq!(token_at(rust, &rt, "usize"), TokenKind::Type);
        assert_eq!(token_at(rust, &rt, "42"), TokenKind::Number);
        assert_eq!(token_at(rust, &rt, "\"hi\""), TokenKind::String);
        assert_eq!(token_at(rust, &rt, "// 注释"), TokenKind::Comment);

        let py = "def greet(name): return \"#hi\"  # real";
        let pt = highlight_line(py, SyntaxLanguage::Python);
        assert_eq!(token_at(py, &pt, "def"), TokenKind::Keyword);
        assert_eq!(token_at(py, &pt, "greet"), TokenKind::Function);
        assert_eq!(token_at(py, &pt, "\"#hi\""), TokenKind::String);
        assert_eq!(token_at(py, &pt, "# real"), TokenKind::Comment);

        let json = "{\"name\": \"fcompare\", \"ok\": true, \"count\": 3}";
        let jt = highlight_line(json, SyntaxLanguage::Json);
        assert_eq!(token_at(json, &jt, "\"name\""), TokenKind::Type);
        assert_eq!(token_at(json, &jt, "\"fcompare\""), TokenKind::String);
        assert_eq!(token_at(json, &jt, "true"), TokenKind::Constant);

        let c = "#include <stdio.h>";
        let ct = highlight_line(c, SyntaxLanguage::C);
        assert_eq!(token_at(c, &ct, "#include"), TokenKind::Preprocessor);

        let ra = "#[derive(Debug)]";
        let rat = highlight_line(ra, SyntaxLanguage::Rust);
        assert_eq!(
            token_at(ra, &rat, "#[derive(Debug)]"),
            TokenKind::Preprocessor
        );
    }

    #[test]
    fn sql_markup_and_tokens_in_range_work() {
        let sql = "SELECT id FROM t WHERE x = 1; -- done";
        let st = highlight_line(sql, SyntaxLanguage::Sql);
        assert_eq!(token_at(sql, &st, "SELECT"), TokenKind::Keyword);
        assert_eq!(token_at(sql, &st, "1"), TokenKind::Number);
        assert_eq!(token_at(sql, &st, "-- done"), TokenKind::Comment);

        let xml = "<a href=\"x\">hi</a>";
        let xt = highlight_line(xml, SyntaxLanguage::Xml);
        assert_eq!(token_at(xml, &xt, "a"), TokenKind::Type);
        assert_eq!(token_at(xml, &xt, "\"x\""), TokenKind::String);

        let line = "fn value() -> usize { 10 }";
        let tokens = highlight_line(line, SyntaxLanguage::Rust);
        // Intersect with an arbitrary slice that spans several tokens.
        let a = line.find("value").unwrap();
        let b = line.len() - 2;
        let pieces = tokens_in_range(line, &tokens, a, b);
        assert_eq!(pieces.first().map(|p| p.0), Some(a));
        assert_eq!(pieces.last().map(|p| p.1), Some(b));
        for w in pieces.windows(2) {
            assert_eq!(w[0].1, w[1].0);
        }
        assert!(pieces.iter().any(|p| p.2 == TokenKind::Function));
        assert!(pieces.iter().any(|p| p.2 == TokenKind::Type));
    }

    #[test]
    fn syntax_colors_exist_for_non_plain_kinds_and_adapt_to_theme() {
        for kind in [
            TokenKind::Keyword,
            TokenKind::String,
            TokenKind::Number,
            TokenKind::Comment,
            TokenKind::Type,
            TokenKind::Function,
            TokenKind::Preprocessor,
            TokenKind::Constant,
        ] {
            assert!(token_color_hex(kind, true).is_some());
            assert_ne!(token_color_hex(kind, true), token_color_hex(kind, false));
        }
        assert_eq!(token_color_hex(TokenKind::Plain, true), None);
    }
}
