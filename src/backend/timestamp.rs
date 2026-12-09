//! Capture time from file names.

/// Unix timestamp from a screenshot file name (Shotcove, macOS, Android, Windows and generic
/// date-time patterns).
pub(crate) fn parse_timestamp_from_filename(name: &str) -> Option<i64> {
    use chrono::NaiveDateTime;

    let stem = std::path::Path::new(name).file_stem()?.to_str()?;

    let try_parse = |s: &str, fmt: &str| -> Option<i64> {
        NaiveDateTime::parse_from_str(s, fmt)
            .ok()
            .map(|dt| dt.and_utc().timestamp())
    };

    // 1. Shotcove: 2026-06-11_16-36-58[-123]
    if stem.len() >= 19 && stem.is_char_boundary(19) {
        if let Some(ts) = try_parse(&stem[..19], "%Y-%m-%d_%H-%M-%S") {
            return Some(ts);
        }
    }

    // 2. macOS: "... 2026-06-11 at 16.36.58 [AM]"
    if let Some(at_idx) = stem.find(" at ") {
        if stem.is_char_boundary(at_idx) && stem.is_char_boundary(at_idx + 4) {
            let before = stem[..at_idx].trim();
            let rest = stem[at_idx + 4..].trim();
            // The date is the last 10 characters of `before`
            if before.len() >= 10 && before.is_char_boundary(before.len() - 10) {
                let date_str = &before[before.len() - 10..];
                let tokens: Vec<&str> = rest.split_whitespace().collect();
                if let Some(raw_time) = tokens.first() {
                    // Trim milliseconds
                    let time_str = {
                        let third_dot = raw_time.match_indices('.').nth(2).map(|(i, _)| i);
                        if let Some(pos) = third_dot {
                            &raw_time[..pos]
                        } else {
                            raw_time
                        }
                    };
                    let ampm = tokens.get(1).map(|s| s.to_ascii_uppercase());
                    // 12-hour clock
                    if matches!(ampm.as_deref(), Some("AM") | Some("PM")) {
                        let combined = format!("{} {} {}", date_str, time_str, ampm.unwrap());
                        if let Some(ts) = try_parse(&combined, "%Y-%m-%d %I.%M.%S %p") {
                            return Some(ts);
                        }
                    }
                    let combined = format!("{} {}", date_str, time_str);
                    if let Some(ts) = try_parse(&combined, "%Y-%m-%d %H.%M.%S") {
                        return Some(ts);
                    }
                }
            }
        }
    }

    // 3. Screenshot_...
    if let Some(uidx) = stem.find('_') {
        if stem.is_char_boundary(uidx + 1) {
            let after = &stem[uidx + 1..];
            // 20260611-163658
            if after.len() >= 15 && after.is_char_boundary(15) {
                if let Some(ts) = try_parse(&after[..15], "%Y%m%d-%H%M%S") {
                    return Some(ts);
                }
            }
            // 2026-06-11-16-36-58
            if after.len() >= 19 && after.is_char_boundary(19) {
                if let Some(ts) = try_parse(&after[..19], "%Y-%m-%d-%H-%M-%S") {
                    return Some(ts);
                }
            }
        }
    }

    // 4. 20260611_163658
    if stem.len() >= 15 && stem.is_char_boundary(15) {
        if let Some(ts) = try_parse(&stem[..15], "%Y%m%d_%H%M%S") {
            return Some(ts);
        }
    }

    // 5. Any YYYY-MM-DD followed by a time
    let bytes = stem.as_bytes();
    let mut i = 0usize;
    while i + 10 <= bytes.len() {
        if !stem.is_char_boundary(i) || !stem.is_char_boundary(i + 10) {
            i += 1;
            continue;
        }
        // YYYY-MM-DD
        if bytes[i + 4] == b'-'
            && bytes[i + 7] == b'-'
            && bytes[i..i + 4].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 5..i + 7].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 8..i + 10].iter().all(|b| b.is_ascii_digit())
        {
            let date_str = &stem[i..i + 10];
            let rest =
                stem[i + 10..].trim_start_matches(|c: char| c == ' ' || c == '_' || c == 'T');

            // HH-MM-SS or HH:MM:SS
            if rest.len() >= 8 && rest.is_char_boundary(8) {
                for sep in ['-', ':'] {
                    let cand = format!("{} {}", date_str, &rest[..8].replace(sep, ":"));
                    if let Some(ts) = try_parse(&cand, "%Y-%m-%d %H:%M:%S") {
                        return Some(ts);
                    }
                }
            }
            // HHMMSS
            if rest.len() >= 6
                && rest.is_char_boundary(6)
                && rest[..6].chars().all(|c| c.is_ascii_digit())
            {
                let cand = format!("{} {}", date_str, &rest[..6]);
                if let Some(ts) = try_parse(&cand, "%Y-%m-%d %H%M%S") {
                    return Some(ts);
                }
            }
        }
        i += 1;
    }

    None
}
