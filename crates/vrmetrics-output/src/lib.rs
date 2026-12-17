use vrmetrics_core::{Field, MetricSample};

fn escape(value: &str, equals: bool) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch == '\\' || ch == ' ' || ch == ',' || (equals && ch == '=') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn valid(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_control)
}

/// Returns None for invalid samples or samples with no available fields.
pub fn line_protocol(sample: &MetricSample) -> Option<String> {
    if !valid(&sample.measurement) || sample.measurement.starts_with('#') {
        return None;
    }
    let mut line = escape(&sample.measurement, false);
    for (key, value) in &sample.tags {
        if !valid(key) || !valid(value) {
            return None;
        }
        line.push_str(&format!(",{}={}", escape(key, true), escape(value, true)));
    }
    let mut fields = Vec::new();
    for (key, value) in &sample.fields {
        if !valid(key) {
            return None;
        }
        let value = match value {
            Field::Integer(n) => format!("{n}i"),
            Field::Float(n) if n.is_finite() => n.to_string(),
            Field::Float(_) => continue,
            Field::Boolean(b) => b.to_string(),
            Field::Text(s) if !s.chars().any(char::is_control) => {
                format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
            }
            Field::Text(_) => return None,
        };
        fields.push(format!("{}={value}", escape(key, true)));
    }
    if fields.is_empty() {
        return None;
    }
    Some(format!(
        "{line} {} {}",
        fields.join(","),
        sample.timestamp_ns
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MetricSample {
        MetricSample {
            measurement: "system".into(),
            tags: [("host".into(), "pc 1".into())].into(),
            fields: [("ram".into(), Field::Integer(42))].into(),
            timestamp_ns: 123,
        }
    }

    #[test]
    fn encodes_integer_and_tag() {
        assert_eq!(
            line_protocol(&sample()).as_deref(),
            Some("system,host=pc\\ 1 ram=42i 123")
        );
    }

    #[test]
    fn omits_non_finite() {
        let mut s = sample();
        s.fields.insert("bad".into(), Field::Float(f64::NAN));
        assert_eq!(line_protocol(&s), line_protocol(&sample()));
        s.fields.remove("ram");
        assert_eq!(line_protocol(&s), None);
    }

    #[test]
    fn rejects_line_injection() {
        let mut s = sample();
        s.measurement = "system\nother".into();
        assert_eq!(line_protocol(&s), None);
    }
}
