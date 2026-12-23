//! Looking things up in a value. What isn't there reads as empty, since logs differ between versions.

use crate::Json;

static NULL: Json = Json::Null;

impl Json {
    /// The first field `name` of an object. Anything else has only null fields.
    pub fn get(&self, name: &str) -> &Json {
        for (key, value) in self.fields() {
            if key.as_slice() == name.as_bytes() {
                return value;
            }
        }
        &NULL
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => std::str::from_utf8(text).ok(),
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

    pub fn fields(&self) -> &[(Vec<u8>, Json)] {
        match self {
            Json::Object(fields) => fields.as_slice(),
            _ => &[],
        }
    }

    /// Every text in the value, one on each line.
    pub fn all_text(&self, into: &mut String) {
        match self {
            Json::Text(_) => {
                into.push_str(self.str());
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
