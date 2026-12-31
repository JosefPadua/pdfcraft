//! How a decimal number is written for people in a form's language: what an XFA form's locale gives (XFA 3.3,
//! `localeSet`). Shared by the forms layout, which writes it into a field, and the field's appearance and saved value.

/// Longest number written in groups; longer text is shown as it is.
const MAX_LEN: usize = 64;

/// The symbols and decimal places of a language's plain number pattern, such as `z,zz9.zz`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberLook {
    pub decimal: char,
    /// Between groups of three digits.
    pub grouping: char,
    pub minus: char,
    /// Decimal places always written.
    pub min_places: usize,
    /// Most decimal places written; more are rounded.
    pub max_places: usize,
}

/// Sign, whole digits and decimal digits of a number written as data holds it (`-1234.5`).
fn parts(value: &str) -> Option<(bool, &str, &str)> {
    let (negative, digits) = value.strip_prefix('-').map_or((false, value), |rest| (true, rest));
    let (whole, places) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (value.len() <= MAX_LEN && !whole.is_empty() && all_digits(whole) && all_digits(places)).then_some((negative, whole, places))
}

/// `digits` rounded half up to `keep` of them after the first `whole`: the whole digits and the decimal ones.
fn rounded(whole: &str, places: &str, keep: usize) -> (String, String) {
    if places.len() <= keep {
        return (whole.to_string(), places.to_string());
    }
    let mut digits: Vec<u8> = whole.bytes().chain(places.bytes().take(keep)).collect();
    if places.as_bytes().get(keep).is_some_and(|d| *d >= b'5') {
        let mut carry = true;
        for d in digits.iter_mut().rev() {
            if *d == b'9' {
                *d = b'0';
            } else {
                *d += 1;
                carry = false;
                break;
            }
        }
        if carry {
            digits.insert(0, b'1');
        }
    }
    let mut text: String = digits.into_iter().map(char::from).collect();
    let places = text.split_off(text.len().saturating_sub(keep));
    (text, places)
}

impl NumberLook {
    /// The look a locale's number pattern and symbols give. `None` for a pattern other than groups of three digits
    /// with decimal places, and for symbols that couldn't be told apart.
    pub fn new(pattern: &str, decimal: char, grouping: char, minus: char) -> Option<Self> {
        let places = pattern.trim().strip_prefix("z,zz9")?;
        let places = if places.is_empty() { "" } else { places.strip_prefix('.')? };
        let min_places = places.chars().take_while(|c| *c == '9').count();
        let known = places.chars().skip(min_places).all(|c| matches!(c, 'z' | 'Z')) && places.len() <= 15;
        let symbols = [decimal, grouping, minus];
        let distinct = decimal != grouping && minus != decimal && minus != grouping;
        (known && distinct && !symbols.iter().any(char::is_ascii_alphanumeric)).then_some(Self {
            decimal,
            grouping,
            minus,
            min_places,
            max_places: places.len(),
        })
    }

    /// `value`, as the data holds it, written for people: `15000.50` as `15 000,5`. Text that isn't a number stays.
    pub fn show(&self, value: &str) -> String {
        let Some((negative, whole, places)) = parts(value.trim()) else { return value.to_string() };
        let (whole, places) = rounded(whole, places, self.max_places);
        let whole = whole.trim_start_matches('0');
        let whole = if whole.is_empty() { "0" } else { whole };
        let mut places = places;
        while places.len() > self.min_places && places.ends_with('0') {
            places.pop();
        }
        while places.len() < self.min_places {
            places.push('0');
        }
        let mut out = String::new();
        if negative && (whole != "0" || places.bytes().any(|b| b != b'0')) {
            out.push(self.minus);
        }
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                out.push(self.grouping);
            }
            out.push(c);
        }
        if !places.is_empty() {
            out.push(self.decimal);
            out.push_str(&places);
        }
        out
    }

    /// Typed text as the data holds it: `15 000,50` as `15000.50`. Text that already is such a number stays, and so
    /// does text that is no number.
    pub fn typed(&self, text: &str) -> String {
        let trimmed = text.trim();
        if parts(trimmed).is_some() {
            return trimmed.to_string();
        }
        if trimmed.len() > 2 * MAX_LEN {
            return text.to_string();
        }
        let (whole, places) = trimmed.split_once(self.decimal).unwrap_or((trimmed, ""));
        let whole: String = whole.chars().filter(|c| *c != self.grouping && !c.is_whitespace()).collect();
        let whole = whole.strip_prefix(self.minus).map_or(whole.clone(), |rest| format!("-{rest}"));
        let number = if places.is_empty() { whole } else { format!("{whole}.{places}") };
        if parts(&number).is_some() { number } else { text.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn czech() -> NumberLook {
        NumberLook::new("z,zz9.zz", ',', '\u{a0}', '-').expect("a pattern PdfCraft reads")
    }

    #[test]
    fn numbers_show_in_groups_with_the_decimal_places_they_need() {
        for (value, shown) in [
            ("15000", "15\u{a0}000"),
            ("15000.00", "15\u{a0}000"),
            ("15000.50", "15\u{a0}000,5"),
            ("1234567.8915", "1\u{a0}234\u{a0}567,89"),
            ("12345678", "12\u{a0}345\u{a0}678"),
            ("999.999", "1\u{a0}000"),
            ("500", "500"),
            ("007", "7"),
            ("0", "0"),
            ("-1500.25", "-1\u{a0}500,25"),
            ("-0.001", "0"),
        ] {
            assert_eq!(czech().show(value), shown, "{value}");
        }
    }

    #[test]
    fn text_that_is_no_number_stays() {
        let long = "1".repeat(MAX_LEN + 1);
        for text in ["", "z pohledávky", "1e5", "1.2.3", "-", ".5", long.as_str()] {
            assert_eq!(czech().show(text), text);
            assert_eq!(czech().typed(text), text);
        }
    }

    #[test]
    fn typed_numbers_are_kept_as_the_data_holds_them() {
        for (typed, kept) in
            [("15000,5", "15000.5"), ("15 000,50", "15000.50"), ("15\u{a0}000", "15000"), ("15000.5", "15000.5"), ("-1 500,25", "-1500.25")]
        {
            assert_eq!(czech().typed(typed), kept, "{typed}");
        }
        assert_eq!(czech().typed("1,2,3"), "1,2,3");
    }

    #[test]
    fn only_patterns_and_symbols_that_can_be_read_give_a_look() {
        assert_eq!(NumberLook::new("z,zz9.99", '.', ',', '-').map(|l| l.show("1500")).as_deref(), Some("1,500.00"));
        for pattern in ["", "$z,zz9.99", "zz,zz,zz9.zz", "z,zz9.zz%"] {
            assert_eq!(NumberLook::new(pattern, '.', ',', '-'), None, "{pattern}");
        }
        assert_eq!(NumberLook::new("z,zz9.zz", ',', ',', '-'), None);
    }
}
