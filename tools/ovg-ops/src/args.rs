//! Minimal `--name value` / `--name=value` parser; std only.

use std::path::PathBuf;

pub struct Args {
    pub positional: Vec<String>,
    options: Vec<(String, String)>,
}

/// `value_options` lists the long options (without `--`) that take a value;
/// `flags` lists the boolean ones. Anything else starting with `--` is rejected.
pub fn parse(argv: &[String], value_options: &[&str], flags: &[&str]) -> Result<Args, String> {
    let mut positional = Vec::new();
    let mut options = Vec::new();
    let mut index = 0;
    while index < argv.len() {
        let item = &argv[index];
        index += 1;
        if let Some(body) = item.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (body, None),
            };
            if flags.contains(&name) && inline.is_none() {
                options.push((name.to_owned(), String::new()));
            } else if value_options.contains(&name) {
                let value = match inline {
                    Some(value) => value,
                    None => {
                        let next = argv
                            .get(index)
                            .ok_or_else(|| format!("argument --{name}: expected one argument"))?;
                        index += 1;
                        next.clone()
                    }
                };
                options.push((name.to_owned(), value));
            } else {
                return Err(format!("unrecognized arguments: {item}"));
            }
        } else {
            positional.push(item.clone());
        }
    }
    Ok(Args {
        positional,
        options,
    })
}

impl Args {
    /// Last occurrence wins, as with argparse.
    pub fn opt(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    #[cfg(test)]
    pub fn flag(&self, name: &str) -> bool {
        self.options.iter().any(|(key, _)| key == name)
    }

    pub fn req(&self, name: &str) -> Result<&str, String> {
        self.opt(name)
            .ok_or_else(|| format!("the following arguments are required: --{name}"))
    }

    pub fn req_i64(&self, name: &str) -> Result<i64, String> {
        self.req(name)?
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("argument --{name}: invalid int value"))
    }

    pub fn req_path(&self, name: &str) -> Result<PathBuf, String> {
        self.req(name).map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_positionals_values_and_flags() {
        let args = parse(
            &v(&["m.json", "--role", "api", "--attempt=2", "--fast"]),
            &["role", "attempt"],
            &["fast"],
        )
        .unwrap();
        assert_eq!(args.positional, vec!["m.json"]);
        assert_eq!(args.req("role").unwrap(), "api");
        assert_eq!(args.req_i64("attempt").unwrap(), 2);
        assert!(args.flag("fast"));
        assert!(args.req("missing").is_err());
    }

    #[test]
    fn rejects_unknown_options_and_missing_values() {
        assert!(parse(&v(&["--nope"]), &["role"], &[]).is_err());
        assert!(parse(&v(&["--role"]), &["role"], &[]).is_err());
    }
}
