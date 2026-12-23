//! Reads one JSON value, as RFC 8259 defines it.

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// The number as it is written.
    Number(String),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// Deeper values are refused, so that a hostile line can't use up the stack.
const MAX_DEPTH: usize = 128;

static NULL: Json = Json::Null;

impl Json {
    /// The field `name` of an object. Anything else has only null fields.
    pub fn get(&self, name: &str) -> &Json {
        if let Json::Object(fields) = self {
            for (key, value) in fields {
                if key.as_str() == name {
                    return value;
                }
            }
        }
        &NULL
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text.as_str()),
            _ => None,
        }
    }

    pub fn str(&self) -> &str {
        self.text().unwrap_or("")
    }

    pub fn is_true(&self) -> bool {
        matches!(self, Json::Bool(true))
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    pub fn list(&self) -> &[Json] {
        match self {
            Json::List(items) => items.as_slice(),
            _ => &[],
        }
    }

    pub fn fields(&self) -> &[(String, Json)] {
        match self {
            Json::Object(fields) => fields.as_slice(),
            _ => &[],
        }
    }

    /// Every text in the value, one on each line.
    pub fn all_text(&self, into: &mut String) {
        match self {
            Json::Text(text) => {
                into.push_str(text);
                into.push('\n');
            }
            Json::List(items) => {
                for item in items {
                    item.all_text(into);
                }
            }
            Json::Object(fields) => {
                for (_, value) in fields {
                    value.all_text(into);
                }
            }
            _ => {}
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

/// The value that the whole text is, or nothing if it isn't JSON.
pub fn parse(text: &str) -> Option<Json> {
    let mut reader = Reader { bytes: text.as_bytes(), at: 0 };
    let value = reader.value(0)?;
    reader.space();
    if reader.at == reader.bytes.len() { Some(value) } else { None }
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> Option<()> {
        if self.peek() != Some(byte) {
            return None;
        }
        self.at += 1;
        Some(())
    }

    fn word(&mut self, word: &[u8], value: Json) -> Option<Json> {
        for byte in word {
            self.eat(*byte)?;
        }
        Some(value)
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.space();
        match self.peek()? {
            b'n' => self.word(b"null", Json::Null),
            b't' => self.word(b"true", Json::Bool(true)),
            b'f' => self.word(b"false", Json::Bool(false)),
            b'"' => Some(Json::Text(self.string()?)),
            b'[' => self.items(depth),
            b'{' => self.object(depth),
            _ => self.number(),
        }
    }

    fn items(&mut self, depth: usize) -> Option<Json> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Some(Json::List(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.space();
            match self.peek()? {
                b',' => self.at += 1,
                b']' => {
                    self.at += 1;
                    return Some(Json::List(items));
                }
                _ => return None,
            }
        }
    }

    fn object(&mut self, depth: usize) -> Option<Json> {
        self.eat(b'{')?;
        let mut fields = Vec::new();
        self.space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Some(Json::Object(fields));
        }
        loop {
            self.space();
            let key = self.string()?;
            self.space();
            self.eat(b':')?;
            let value = self.value(depth + 1)?;
            fields.push((key, value));
            self.space();
            match self.peek()? {
                b',' => self.at += 1,
                b'}' => {
                    self.at += 1;
                    return Some(Json::Object(fields));
                }
                _ => return None,
            }
        }
    }

    fn digits(&mut self) -> Option<()> {
        let start = self.at;
        while let Some(b'0'..=b'9') = self.peek() {
            self.at += 1;
        }
        if self.at > start { Some(()) } else { None }
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        if self.peek() == Some(b'0') {
            self.at += 1;
        } else {
            self.digits()?;
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            self.digits()?;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.at += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.at += 1;
            }
            self.digits()?;
        }
        Some(Json::Number(String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned()))
    }

    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        let mut text: Vec<u8> = Vec::new();
        loop {
            let start = self.at;
            while let Some(byte) = self.peek() {
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                self.at += 1;
            }
            text.extend_from_slice(&self.bytes[start..self.at]);
            match self.peek()? {
                b'"' => {
                    self.at += 1;
                    return Some(String::from_utf8_lossy(&text).into_owned());
                }
                b'\\' => {
                    self.at += 1;
                    let next = self.escape()?;
                    let mut buffer = [0u8; 4];
                    text.extend_from_slice(next.encode_utf8(&mut buffer).as_bytes());
                }
                _ => return None,
            }
        }
    }

    fn escape(&mut self) -> Option<char> {
        let byte = self.peek()?;
        self.at += 1;
        Some(match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.hex4()?;
                if !(0xd800..0xdc00).contains(&first) {
                    return Some(char::from_u32(first).unwrap_or('\u{fffd}'));
                }
                let back = self.at;
                if self.eat(b'\\').is_some() && self.eat(b'u').is_some() {
                    if let Some(second) = self.hex4() {
                        if (0xdc00..0xe000).contains(&second) {
                            let code = 0x10000 + (first - 0xd800) * 0x400 + (second - 0xdc00);
                            return Some(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                    }
                }
                self.at = back;
                '\u{fffd}'
            }
            _ => return None,
        })
    }

    fn hex4(&mut self) -> Option<u32> {
        let mut code = 0;
        for _ in 0..4 {
            let digit = (self.peek()? as char).to_digit(16)?;
            code = code * 16 + digit;
            self.at += 1;
        }
        Some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> Option<String> {
        parse(source).and_then(|value| value.text().map(|text| text.to_string()))
    }

    #[test]
    fn reads_every_kind() {
        let value = parse(r#" {"a":[1,-2.5e+3,true,false,null],"b":{"c":"d"}} "#).unwrap();
        assert_eq!(value.get("a").list().len(), 5);
        assert_eq!(value.get("a").list()[1], Json::Number("-2.5e+3".to_string()));
        assert_eq!(value.get("b").get("c").str(), "d");
        assert!(value.get("missing").is_null());
    }

    #[test]
    fn reads_escapes() {
        assert_eq!(text(r#""a\n\"\\\/\u00e9\ud83d\ude00""#).unwrap(), "a\n\"\\/\u{e9}\u{1f600}");
        assert_eq!(text(r#""\ud83dx""#).unwrap(), "\u{fffd}x");
        assert_eq!(text(r#""\ud83d\u0041""#).unwrap(), "\u{fffd}A");
    }

    #[test]
    fn refuses_what_is_not_json() {
        for bad in ["", "{", "[1,]", "{\"a\"}", "01", "1.", "\"a", "\"\\x\"", "\"\n\"", "nul", "[1] 2", "\0\0", "-", "+1"] {
            assert!(parse(bad).is_none(), "accepted {bad:?}");
        }
    }

    #[test]
    fn refuses_deep_nesting() {
        assert!(parse(&"[".repeat(100_000)).is_none());
        let fits = format!("{}{}", "[".repeat(100), "]".repeat(100));
        assert!(parse(&fits).is_some());
    }
}
