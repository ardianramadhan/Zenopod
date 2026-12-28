// Kalkulator & durasi untuk kotak cari / perintah suara (port lib/calc.js). Parser sendiri (tanpa eval).
// Mendukung + - * / x × ÷ % ^ dan kurung; koma atau titik sebagai desimal.

use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Token {
    Num(f64),
    Op(char),
}

// Gaya Indonesia: "250.000" = 250 ribu, "1.250.000,5" = koma desimal; "2.5" tetap 2,5.
fn parse_number(raw: &str) -> Option<f64> {
    static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,3}(\.\d{3})+$").unwrap());
    let text = if raw.contains(',') {
        raw.replace('.', "").replacen(',', ".", 1)
    } else if THOUSANDS.is_match(raw) {
        raw.replace('.', "")
    } else {
        raw.to_string()
    };
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn tokenize(text: &str) -> Option<Vec<Token>> {
    let src: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            'x' | 'X' | '×' => '*',
            '÷' | ':' => '/',
            c => c,
        })
        .collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        if c.is_ascii_digit() || c == '.' || c == ',' {
            let mut j = i;
            while j < src.len() && (src[j].is_ascii_digit() || src[j] == '.' || src[j] == ',') {
                j += 1;
            }
            tokens.push(Token::Num(parse_number(&src[i..j].iter().collect::<String>())?));
            i = j;
        } else if "+-*/%^()".contains(c) {
            tokens.push(Token::Op(c));
            i += 1;
        } else {
            return None;
        }
    }
    Some(tokens)
}

// expr := term (('+'|'-') term)* ; term := power (('*'|'/'|'%') power)* ; power := unary ('^' power)?
struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn take(&mut self) -> Option<Token> {
        let t = self.peek();
        self.pos += 1;
        t
    }

    fn primary(&mut self) -> Option<f64> {
        match self.take()? {
            Token::Num(n) => Some(n),
            Token::Op('(') => {
                let v = self.expr()?;
                (self.take()? == Token::Op(')')).then_some(v)
            }
            _ => None,
        }
    }

    fn unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(Token::Op('-')) => {
                self.take();
                Some(-self.unary()?)
            }
            Some(Token::Op('+')) => {
                self.take();
                self.unary()
            }
            _ => self.primary(),
        }
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.peek() == Some(Token::Op('^')) {
            self.take();
            return Some(base.powf(self.power()?));
        }
        Some(base)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(Token::Op(op @ ('*' | '/' | '%'))) = self.peek() {
            self.take();
            // "50%" di akhir / sebelum operator = persen; "10 % 3" = sisa bagi.
            if op == '%' && !matches!(self.peek(), Some(Token::Num(_))) {
                v /= 100.0;
                continue;
            }
            let r = self.power()?;
            v = match op {
                '*' => v * r,
                '/' => v / r,
                _ => v % r,
            };
        }
        Some(v)
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(Token::Op(op @ ('+' | '-'))) = self.peek() {
            self.take();
            let r = self.term()?;
            v = if op == '+' { v + r } else { v - r };
        }
        Some(v)
    }
}

pub fn evaluate(text: &str) -> Option<f64> {
    let tokens = tokenize(text)?;
    if tokens.is_empty() {
        return None;
    }
    let mut parser = Parser { tokens, pos: 0 };
    let value = parser.expr()?;
    (parser.pos == parser.tokens.len() && value.is_finite()).then_some(value)
}

// Teks terlihat seperti hitungan: diawali "=", atau angka dengan setidaknya satu operator.
pub fn looks_like_math(text: &str) -> bool {
    static CHARS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[\d\s.,()+\-*/x×÷%^]+$").unwrap());
    static OPERATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\d\s*[+\-*/x×÷%^]\s*[\d(]|\d%$").unwrap());
    let t = text.trim();
    t.starts_with('=') || (CHARS.is_match(t) && OPERATOR.is_match(t))
}

// Seperti Intl.NumberFormat('id-ID', { maximumFractionDigits: 8 }): titik ribuan, koma desimal.
pub fn format(value: f64) -> String {
    let fixed = format!("{:.8}", value.abs());
    let (int, frac) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let frac = frac.trim_end_matches('0');
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    let negative = value < 0.0 && (int != "0" || !frac.is_empty());
    format!("{}{}{}{}", if negative { "-" } else { "" }, grouped, if frac.is_empty() { "" } else { "," }, frac)
}

// "10 menit", "1 jam 30 menit", "30 detik", "90" (= menit) → milidetik.
pub fn parse_duration(text: &str) -> Option<i64> {
    static PART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d+(?:[.,]\d+)?)\s*(jam|j|h|menit|mnt|m|detik|dtk|d|s)\b").unwrap());
    static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+(?:[.,]\d+)?)").unwrap());
    let t = text.to_lowercase();
    let num = |s: &str| s.replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let mut ms = 0.0;
    let mut found = false;
    for m in PART.captures_iter(&t) {
        let unit = &m[2];
        let scale = match unit {
            "jam" | "j" | "h" => 3_600_000.0,
            "detik" | "dtk" | "d" | "s" => 1000.0,
            _ => 60_000.0,
        };
        ms += num(&m[1]) * scale;
        found = true;
    }
    if !found {
        if let Some(bare) = BARE.captures(&t) {
            ms = num(&bare[1]) * 60_000.0;
        }
    }
    (ms > 0.0 && ms <= 24.0 * 3_600_000.0).then(|| ms.round() as i64)
}

pub fn duration_label(ms: i64) -> String {
    let s = (ms as f64 / 1000.0).round() as i64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    let parts: Vec<String> = [(h, "jam"), (m, "menit"), (sec, "detik")]
        .iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect();
    if parts.is_empty() {
        "0 detik".into()
    } else {
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hitungan_dasar_dan_urutan_operasi() {
        assert_eq!(evaluate("2+3*4"), Some(14.0));
        assert_eq!(evaluate("(2+3)*4"), Some(20.0));
        assert_eq!(evaluate("2^3^2"), Some(512.0));
        assert_eq!(evaluate("-5+2"), Some(-3.0));
        assert_eq!(evaluate("10 x 3"), Some(30.0));
        assert_eq!(evaluate("10 ÷ 4"), Some(2.5));
        assert_eq!(evaluate("10:4"), Some(2.5));
    }

    #[test]
    fn angka_gaya_indonesia_dan_persen() {
        assert_eq!(evaluate("250.000*12"), Some(3_000_000.0));
        assert_eq!(evaluate("1.250.000,5+0,5"), Some(1_250_001.0));
        assert_eq!(evaluate("2.5*2"), Some(5.0));
        assert_eq!(evaluate("200000*15%"), Some(30_000.0));
        assert_eq!(evaluate("10 % 3"), Some(1.0));
        assert_eq!(evaluate("50%"), Some(0.5));
    }

    #[test]
    fn masukan_tidak_valid() {
        assert_eq!(evaluate(""), None);
        assert_eq!(evaluate("2+"), None);
        assert_eq!(evaluate("(2+3"), None);
        assert_eq!(evaluate("abc"), None);
        assert_eq!(evaluate("1/0"), None);
        assert_eq!(evaluate("1.2.3"), None);
    }

    #[test]
    fn terlihat_seperti_hitungan() {
        assert!(looks_like_math("= 5"));
        assert!(looks_like_math("250.000*12"));
        assert!(looks_like_math("20%"));
        assert!(looks_like_math("3 x 4"));
        assert!(!looks_like_math("spotify"));
        assert!(!looks_like_math("2026"));
    }

    #[test]
    fn format_id() {
        assert_eq!(format(-1_234_567.123456789), "-1.234.567,12345679");
        assert_eq!(format(1.0 / 3.0), "0,33333333");
        assert_eq!(format(3_000_000.0), "3.000.000");
        assert_eq!(format(0.5), "0,5");
        assert_eq!(format(0.000000001), "0");
    }

    #[test]
    fn durasi() {
        assert_eq!(parse_duration("10 menit"), Some(600_000));
        assert_eq!(parse_duration("1 jam 30 menit"), Some(5_400_000));
        assert_eq!(parse_duration("30 detik"), Some(30_000));
        assert_eq!(parse_duration("90"), Some(5_400_000));
        assert_eq!(parse_duration("1,5 jam"), Some(5_400_000));
        assert_eq!(parse_duration("25 jam"), None);
        assert_eq!(parse_duration("sebentar"), None);
        assert_eq!(duration_label(5_400_000), "1 jam 30 menit");
        assert_eq!(duration_label(30_000), "30 detik");
        assert_eq!(duration_label(0), "0 detik");
    }
}
