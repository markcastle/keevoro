//! Which web addresses a plugin may ask Keevoro to reach.
//!
//! Only `https://` addresses whose host is exactly one the manifest lists,
//! after any `{setting}` in a host pattern is filled from the job's
//! settings. No IP addresses (in any of the forms a browser accepts), no
//! user names or passwords, no ports and no fragments. The address is read
//! with the same parser the app's HTTP client uses, so what is checked is
//! what is sent.

use crate::job::SettingValue;
use keevoro_plugin::Host;

/// The longest address Keevoro will send for a plugin.
const LONGEST_ADDRESS: usize = 8 * 1024;

/// The hosts a plugin may reach in this job, with patterns filled in. A
/// pattern whose setting is empty, or is not one part of a host name,
/// gives no host at all.
pub(crate) fn allowed_hosts(needs: &[Host], settings: &[(String, SettingValue)]) -> Vec<String> {
    needs
        .iter()
        .filter_map(|h| match h {
            Host::Exact(name) => Some(name.clone()),
            Host::Pattern { setting, suffix } => {
                let value = settings.iter().find(|(n, _)| n == setting).and_then(|(_, v)| match v {
                    SettingValue::Text(t) => Some(t.to_ascii_lowercase()),
                    _ => None,
                })?;
                is_label(&value).then(|| format!("{value}.{suffix}"))
            }
        })
        .collect()
}

/// One part of a host name: letters, digits and hyphens, not at either end.
fn is_label(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 63
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !text.starts_with('-')
        && !text.ends_with('-')
}

/// Checks an address the plugin gave and returns it as it will be sent,
/// or a sentence saying why not, for the plugin.
pub(crate) fn check(address: &str, allowed: &[String]) -> Result<(String, String), String> {
    if address.len() > LONGEST_ADDRESS {
        return Err("That address is too long.".into());
    }
    if address
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err("That address has spaces, backslashes or control characters in it.".into());
    }
    let url = url::Url::parse(address).map_err(|_| "That isn't a web address Keevoro can read.".to_string())?;
    if url.scheme() != "https" {
        return Err("Keevoro only makes secure requests, to addresses starting https://.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Addresses with a user name or password in them aren't allowed. Ask for a key instead.".into());
    }
    if url.port().is_some() {
        return Err("Addresses with a port number aren't allowed.".into());
    }
    if url.fragment().is_some() {
        return Err("Addresses with a # part aren't sent.".into());
    }
    let host = match url.host() {
        Some(url::Host::Domain(d)) => d.to_string(),
        Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) => {
            return Err("Addresses that are IP numbers aren't allowed. Use a host name from the plugin's list.".into())
        }
        None => return Err("That address has no host.".into()),
    };
    if !allowed.contains(&host) {
        return Err(format!(
            "{} isn't one of the hosts this plugin said it needs, so Keevoro won't reach it.",
            keevoro_plugin::shown(&host)
        ));
    }
    Ok((url.as_str().to_string(), host))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> Vec<String> {
        vec!["api.example.com".to_string()]
    }

    #[test]
    fn an_address_on_a_listed_host_is_sent_as_read() {
        let (url, host) = check("https://API.example.com/galleries/family-photos?x=1", &allowed()).unwrap();
        assert_eq!(url, "https://api.example.com/galleries/family-photos?x=1");
        assert_eq!(host, "api.example.com");
        // The usual port, written out, is the same address.
        assert!(check("https://api.example.com:443/", &allowed()).is_ok());
    }

    #[test]
    fn every_other_kind_of_address_is_refused_with_a_reason() {
        let refused = [
            ("http://api.example.com/", "secure"),
            ("ftp://api.example.com/", "secure"),
            ("https://elsewhere.example.net/", "isn't one of the hosts"),
            ("https://api.example.com.evil.example.net/", "isn't one of the hosts"),
            ("https://api.example.com./", "isn't one of the hosts"),
            ("https://192.0.2.1/", "IP numbers"),
            ("https://0xc0000201/", "IP numbers"),
            ("https://3221225985/", "IP numbers"),
            ("https://[2001:db8::1]/", "IP numbers"),
            ("https://user@api.example.com/", "user name"),
            ("https://user:pw@api.example.com/", "user name"),
            ("https://api.example.com:8443/", "port"),
            ("https://api.example.com/#top", "# part"),
            ("https://api.example.com\\@elsewhere.example.net/", "backslashes"),
            ("https://api.example.com/a b", "spaces"),
            ("https://api.example.com/\r\nHost: x", "control"),
            ("not an address", "spaces"),
            ("nothing", "can read"),
        ];
        for (address, why) in refused {
            let said = check(address, &allowed()).unwrap_err();
            assert!(said.contains(why), "{address}: {said}");
            assert!(said.ends_with('.'), "{said}");
        }
        let long = format!("https://api.example.com/{}", "a".repeat(9000));
        assert!(check(&long, &allowed()).unwrap_err().contains("too long"));
    }

    #[test]
    fn a_host_pattern_is_filled_from_a_text_setting_and_nothing_else() {
        let needs = vec![
            Host::Exact("api.example.com".into()),
            Host::Pattern {
                setting: "account".into(),
                suffix: "files.example.com".into(),
            },
        ];
        let with = |v: SettingValue| allowed_hosts(&needs, &[("account".to_string(), v)]);
        assert_eq!(
            with(SettingValue::Text("Family-1".into())),
            ["api.example.com", "family-1.files.example.com"]
        );
        for bad in ["", "a.b", "-a", "a/b", "evil.example.net/x", "é"] {
            assert_eq!(with(SettingValue::Text(bad.into())), ["api.example.com"], "{bad}");
        }
        assert_eq!(with(SettingValue::Switch(true)), ["api.example.com"]);
        assert_eq!(allowed_hosts(&needs, &[]), ["api.example.com"]);
    }
}
