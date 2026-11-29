//! Which links the pages may open (`open_url`): https, and only a short list of places. Nothing else leaves the app by a click.

use url::Url;

/// `Ok(url)` when the address may be opened in the person's browser.
pub fn allowed(text: &str) -> Result<Url, String> {
    let u = Url::parse(text.trim()).map_err(|_| "That is not a web address.".to_string())?;
    let refuse = || Err("Grayling opens links to github.com/algoprog, huggingface.co and algoprog.com only.".to_string());
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() || u.port().is_some() {
        return refuse();
    }
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let path = u.path();
    let ok = match host.as_str() {
        "github.com" => path == "/algoprog" || path.starts_with("/algoprog/"),
        "huggingface.co" | "www.huggingface.co" => true,
        "algoprog.com" | "www.algoprog.com" => true,
        _ => false,
    };
    if ok { Ok(u) } else { refuse() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_list() {
        for good in [
            "https://github.com/algoprog/grayling",
            "https://github.com/algoprog",
            "https://github.com/algoprog/grayling/releases",
            "https://huggingface.co/algoprog/grayling-small",
            "https://huggingface.co",
            "https://algoprog.com/",
            "https://www.algoprog.com/cv",
            "  https://algoprog.com  ",
        ] {
            assert!(allowed(good).is_ok(), "{good}");
        }
        for bad in [
            "http://github.com/algoprog",
            "https://github.com/someone-else/x",
            "https://github.com/algoprogevil",
            "https://github.com.evil.com/algoprog",
            "https://evil.com/github.com/algoprog",
            "https://github.com@evil.com/algoprog",
            "https://algoprog.com.evil.com/",
            "https://algoprog.com:8443/",
            "https://user:pw@algoprog.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "x-apple.systempreferences:com.apple.preference.security",
            "ms-settings:privacy",
            "mailto:a@b.c",
            "",
            "algoprog.com",
        ] {
            assert!(allowed(bad).is_err(), "{bad}");
        }
    }
}
