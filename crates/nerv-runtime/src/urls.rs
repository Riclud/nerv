//! URLs as the WHATWG standard parses them, through the `url` crate: its `quirks` module is
//! the standard's own API, setters included. The JS `URL` keeps the parts and asks again
//! whenever one changes.

use nerv_engine::{OpError, Value};
use url::{Url, quirks};

/// The parts of `input`, read against `base` when there is one.
pub fn parse(input: &str, base: Option<&str>) -> Result<Value, OpError> {
    let invalid = || OpError::new("ERR_INVALID_URL", "Invalid URL");

    let url = match base {
        Some(base) => Url::parse(base).and_then(|base| base.join(input)),
        None => Url::parse(input),
    }
    .map_err(|_| invalid())?;

    Ok(parts(&url))
}

/// The parts after setting one of them. A value the standard refuses leaves the URL as it
/// was, without an error, as setters do in browsers.
pub fn set(href: &str, part: &str, value: &str) -> Result<Value, OpError> {
    let mut url = Url::parse(href).map_err(|_| OpError::new("ERR_INVALID_URL", "Invalid URL"))?;

    match part {
        "href" => quirks::set_href(&mut url, value)
            .map_err(|_| OpError::new("ERR_INVALID_URL", "Invalid URL"))?,
        "protocol" => drop(quirks::set_protocol(&mut url, value)),
        "username" => drop(quirks::set_username(&mut url, value)),
        "password" => drop(quirks::set_password(&mut url, value)),
        "host" => drop(quirks::set_host(&mut url, value)),
        "hostname" => drop(quirks::set_hostname(&mut url, value)),
        "port" => drop(quirks::set_port(&mut url, value)),
        "pathname" => quirks::set_pathname(&mut url, value),
        "search" => quirks::set_search(&mut url, value),
        "hash" => quirks::set_hash(&mut url, value),
        _ => {
            return Err(OpError::new(
                "EINVAL",
                format!("a URL has no part called {part}"),
            ));
        }
    }

    Ok(parts(&url))
}

fn parts(url: &Url) -> Value {
    let text = |value: &str| Value::String(value.to_string());

    Value::Object(vec![
        ("href".into(), text(quirks::href(url))),
        ("origin".into(), Value::String(quirks::origin(url))),
        ("protocol".into(), text(quirks::protocol(url))),
        ("username".into(), text(quirks::username(url))),
        ("password".into(), text(quirks::password(url))),
        ("host".into(), text(quirks::host(url))),
        ("hostname".into(), text(quirks::hostname(url))),
        ("port".into(), text(quirks::port(url))),
        ("pathname".into(), text(quirks::pathname(url))),
        ("search".into(), text(quirks::search(url))),
        ("hash".into(), text(quirks::hash(url))),
    ])
}

/// `a=1&b=x+y` as name and value pairs, decoded as the form encoding says.
pub fn parse_query(query: &str) -> Value {
    let pairs = form_urlencoded::parse(query.trim_start_matches('?').as_bytes())
        .map(|(name, value)| {
            Value::Array(vec![
                Value::String(name.into_owned()),
                Value::String(value.into_owned()),
            ])
        })
        .collect();

    Value::Array(pairs)
}

pub fn serialize_query(pairs: Vec<(String, String)>) -> Value {
    let mut serializer = form_urlencoded::Serializer::new(String::new());

    for (name, value) in pairs {
        serializer.append_pair(&name, &value);
    }

    Value::String(serializer.finish())
}
