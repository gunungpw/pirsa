//! Minimal replacement for the `strfmt` crate's `{key:spec}` formatting.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::fmt::Display;
use std::hash::{BuildHasher, Hash};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FmtError {
    Invalid(String),
    TypeError(String),
    KeyError(String),
}

impl Display for FmtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::TypeError(message) => f.write_str(message),
            Self::KeyError(key) => write!(f, "unknown format key: {key}"),
        }
    }
}

impl std::error::Error for FmtError {}

/// Formats `fmt`, replacing `{key}` and `{key:spec}` with values from `vars`.
pub fn strfmt<K, V, S>(fmt: &str, vars: &HashMap<K, V, S>) -> Result<String, FmtError>
where
    K: Borrow<str> + Eq + Hash,
    V: Display,
    S: BuildHasher,
{
    let mut out = String::with_capacity(fmt.len());
    let mut rest = fmt;

    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(FmtError::Invalid(fmt.to_owned()));
        };

        let placeholder = &after[..end];
        if placeholder.is_empty() {
            return Err(FmtError::Invalid(fmt.to_owned()));
        }

        let (key, spec) = match placeholder.split_once(':') {
            Some((key, spec)) => (key, spec),
            None => (placeholder, ""),
        };
        let value = vars
            .get(key)
            .ok_or_else(|| FmtError::KeyError(key.to_owned()))?;

        out.push_str(&format_value(&value.to_string(), spec)?);
        rest = &after[end + 1..];
    }

    out.push_str(rest);
    Ok(out)
}

fn format_value(displayed: &str, spec: &str) -> Result<String, FmtError> {
    if spec.is_empty() {
        return Ok(displayed.to_owned());
    }

    let characters: Vec<char> = spec.chars().collect();
    let mut position = 0;
    let mut fill = ' ';
    let mut align = '>';
    let mut sign = None;

    if characters.len() >= 2 && matches!(characters[1], '<' | '>' | '^') {
        fill = characters[0];
        align = characters[1];
        position = 2;
    } else if !characters.is_empty() && matches!(characters[0], '<' | '>' | '^') {
        align = characters[0];
        position = 1;
    }

    if position < characters.len() && matches!(characters[position], '+' | '-' | ' ') {
        sign = Some(characters[position]);
        position += 1;
    }

    let mut zero_pad = false;
    if position < characters.len() && characters[position] == '0' {
        zero_pad = true;
        position += 1;
    }

    let width_start = position;
    while position < characters.len() && characters[position].is_ascii_digit() {
        position += 1;
    }
    let width: usize = if position > width_start {
        characters[width_start..position]
            .iter()
            .collect::<String>()
            .parse()
            .map_err(|_| FmtError::Invalid(spec.to_owned()))?
    } else {
        0
    };

    let mut precision = None;
    if position < characters.len() && characters[position] == '.' {
        position += 1;
        let start = position;
        while position < characters.len() && characters[position].is_ascii_digit() {
            position += 1;
        }
        if position == start {
            return Err(FmtError::Invalid(spec.to_owned()));
        }
        precision = Some(
            characters[start..position]
                .iter()
                .collect::<String>()
                .parse::<usize>()
                .map_err(|_| FmtError::Invalid(spec.to_owned()))?,
        );
    }

    let kind = characters.get(position).copied();
    if position + usize::from(kind.is_some()) != characters.len() {
        return Err(FmtError::Invalid(spec.to_owned()));
    }

    let numeric = displayed.parse::<f64>().ok();
    let mut text = match (numeric, kind) {
        (Some(number), Some('e')) | (Some(number), Some('E')) => {
            format!("{:.*e}", precision.unwrap_or(6), number)
        }
        (Some(number), Some('%')) => {
            format!("{:.*}%", precision.unwrap_or(6), number * 100.0)
        }
        (Some(number), None | Some('f')) => {
            format!("{:.*}", precision.unwrap_or(6), number)
        }
        (None, None) | (None, Some('s')) => match precision {
            Some(limit) if displayed.chars().count() > limit => {
                displayed.chars().take(limit).collect()
            }
            _ => displayed.to_owned(),
        },
        _ => return Err(FmtError::TypeError(spec.to_owned())),
    };

    if sign == Some('+') && numeric.is_some_and(|number| number >= 0.0) {
        text.insert(0, '+');
    }

    if zero_pad {
        fill = '0';
    }

    let length = text.chars().count();
    if length >= width {
        return Ok(text);
    }

    let padding = width - length;
    let mut out = String::with_capacity(width);
    match align {
        '<' => {
            out.push_str(&text);
            out.extend(std::iter::repeat_n(fill, padding));
        }
        '^' => {
            let left = padding / 2;
            out.extend(std::iter::repeat_n(fill, left));
            out.push_str(&text);
            out.extend(std::iter::repeat_n(fill, padding - left));
        }
        _ => {
            out.extend(std::iter::repeat_n(fill, padding));
            out.push_str(&text);
        }
    }
    Ok(out)
}
