//! JSON as a sketch is written in it: whole numbers, no spaces, the commas
//! put in by themselves.

/// A document as far as it is written.
#[derive(Default)]
pub struct Json(pub Vec<u8>);

impl Json {
    fn comma(&mut self) {
        if !matches!(self.0.last(), None | Some(b'{' | b'[' | b':')) {
            self.0.push(b',');
        }
    }

    /// `{` or `[`.
    pub fn open(&mut self, b: u8) {
        self.comma();
        self.0.push(b);
    }

    pub fn close(&mut self, b: u8) {
        self.0.push(b);
    }

    pub fn key(&mut self, k: &str) {
        self.text(k);
        self.0.push(b':');
    }

    /// A key and the list it opens.
    pub fn list(&mut self, k: &str) {
        self.key(k);
        self.open(b'[');
    }

    pub fn num(&mut self, n: i32) {
        self.comma();
        if n < 0 {
            self.0.push(b'-');
        }
        let mut d = [0u8; 10];
        let (mut at, mut n) = (d.len(), n.unsigned_abs());
        loop {
            at -= 1;
            d[at] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.0.extend_from_slice(&d[at..]);
    }

    pub fn nums(&mut self, all: impl IntoIterator<Item = i32>) {
        for n in all {
            self.num(n);
        }
    }

    /// A list of them.
    pub fn row(&mut self, all: impl IntoIterator<Item = i32>) {
        self.open(b'[');
        self.nums(all);
        self.close(b']');
    }

    pub fn word(&mut self, w: &str) {
        self.comma();
        self.0.extend_from_slice(w.as_bytes());
    }

    pub fn bool(&mut self, b: bool) {
        self.word(if b { "true" } else { "false" });
    }

    pub fn text(&mut self, s: &str) {
        self.comma();
        self.0.extend_from_slice(quote(s).as_bytes());
    }

    pub fn key_num(&mut self, k: &str, n: i32) {
        self.key(k);
        self.num(n);
    }

    pub fn key_text(&mut self, k: &str, s: &str) {
        self.key(k);
        self.text(s);
    }

    pub fn key_bool(&mut self, k: &str, b: bool) {
        self.key(k);
        self.bool(b);
    }
}

/// `s` as a JSON string, quotes and all: the one way a word gets into a
/// sketch.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_and_numbers_are_written_as_json_has_them() {
        assert_eq!(quote("\"><img src=x>\\"), r#""\"><img src=x>\\""#);
        assert_eq!(quote("a\nb\u{1}\u{7f}é"), "\"a\\u000ab\\u0001\\u007fé\"");
        let mut j = Json::default();
        j.open(b'{');
        j.key_num("a", 0);
        j.list("b");
        j.row([i32::MIN, 7, -10]);
        j.row([]);
        j.close(b']');
        j.key_bool("c", true);
        j.close(b'}');
        assert_eq!(j.0, br#"{"a":0,"b":[[-2147483648,7,-10],[]],"c":true}"#);
    }
}
