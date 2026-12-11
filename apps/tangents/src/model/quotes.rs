//! The welcome screen's quote of the day: a short list, one picked by the day (UTC), so the
//! same all day and the next one tomorrow. Add more here.

/// A quote and who said it (as the owner wrote it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    pub text: &'static str,
    pub by: &'static str,
}

pub const QUOTES: &[Quote] = &[Quote { text: "If the tools do not exist, you are spiritually obliged to create them", by: "lorde" }];

/// The quote for the day of `unix_secs`.
pub fn of_day(unix_secs: i64) -> Quote {
    let day = unix_secs.div_euclid(86_400);
    let n = i64::try_from(QUOTES.len()).unwrap_or(1).max(1);
    QUOTES[usize::try_from(day.rem_euclid(n)).unwrap_or(0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_quote_a_day_picked_by_the_date() {
        let day = 20_433 * 86_400;
        assert_eq!(of_day(day), of_day(day + 86_399), "all day the same");
        assert_eq!(of_day(day), QUOTES[(20_433 % QUOTES.len() as i64) as usize]);
        assert_eq!(of_day(-1), QUOTES[QUOTES.len() - 1], "before 1970 too");
        let q = of_day(day);
        assert_eq!((q.text, q.by), ("If the tools do not exist, you are spiritually obliged to create them", "lorde"));
    }
}
