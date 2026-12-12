//! 成绩显示格式，与快应用库的 formatScore 一致。

use serde_json::Number;

fn group(digits: &str) -> String {
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn score(value: &Number, format: &str, unit: Option<&str>) -> String {
    let Some(number) = value.as_f64().filter(|n| n.is_finite()) else { return "-".into() };
    if format == "duration_ms" {
        let total = number.max(0.0).round() as u64;
        let hours = total / 3_600_000;
        let minutes = total % 3_600_000 / 60_000;
        let seconds = total % 60_000 / 1000;
        let centis = total % 1000 / 10;
        return if hours > 0 {
            format!("{hours}:{minutes:02}:{seconds:02}.{centis:02}")
        } else {
            format!("{minutes}:{seconds:02}.{centis:02}")
        };
    }
    let text = if format == "decimal" {
        format!("{:.2}", (number * 100.0).round() / 100.0)
    } else {
        let rounded = number.abs().round() as u64;
        let sign = if number < 0.0 && rounded > 0 { "-" } else { "" };
        format!("{sign}{}", group(&rounded.to_string()))
    };
    match unit {
        Some(unit) if !unit.is_empty() => format!("{text}{unit}"),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::score;
    use serde_json::Number;

    #[test]
    fn formats_like_the_quickapp_library() {
        assert_eq!(score(&Number::from(87400), "integer", None), "87,400");
        assert_eq!(score(&Number::from(-1234567), "integer", None), "-1,234,567");
        assert_eq!(score(&Number::from(83456), "duration_ms", None), "1:23.45");
        assert_eq!(score(&Number::from(3723000), "duration_ms", None), "1:02:03.00");
        assert_eq!(score(&Number::from_f64(3.14159).unwrap(), "decimal", None), "3.14");
        assert_eq!(score(&Number::from(12), "integer", Some("分")), "12分");
    }
}
