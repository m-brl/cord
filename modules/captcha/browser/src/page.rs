//! The page that shows the challenge.

use cord_http::{Captcha, CaptchaError};

/// The only `captcha_service` this page can render.
const HCAPTCHA: &str = "hcaptcha";

const TEMPLATE: &str = include_str!("page.html");
/// Where [`TEMPLATE`] takes the challenge, as a JavaScript object.
const SLOT: &str = "{{challenge}}";

/// The page for `challenge`, or why it cannot be shown.
pub(crate) fn render(challenge: &Captcha) -> Result<String, CaptchaError> {
    if let Some(service) = challenge.captcha_service.as_deref()
        && service != HCAPTCHA
    {
        return Err(CaptchaError(format!(
            "unsupported captcha service: {service}"
        )));
    }
    let sitekey = challenge
        .captcha_sitekey
        .as_deref()
        .ok_or_else(|| CaptchaError("the challenge has no site key".to_owned()))?;
    let data = serde_json::json!({
        "sitekey": sitekey,
        "rqdata": challenge.captcha_rqdata,
    });
    Ok(TEMPLATE.replace(SLOT, &script_safe_json(&data)))
}

/// JSON that can sit inside a `<script>` element: `<` only appears in strings, where
/// the `\u003c` escape means the same, so no `</script>` can close the element early.
fn script_safe_json(value: &serde_json::Value) -> String {
    value.to_string().replace('<', "\\u003c")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn challenge(service: Option<&str>, sitekey: Option<&str>, rqdata: Option<&str>) -> Captcha {
        Captcha {
            captcha_service: service.map(str::to_owned),
            captcha_sitekey: sitekey.map(str::to_owned),
            captcha_rqdata: rqdata.map(str::to_owned),
            ..Captcha::default()
        }
    }

    #[test]
    fn embeds_the_challenge() {
        let page = render(&challenge(Some("hcaptcha"), Some("key-1"), Some("data"))).unwrap();
        assert!(page.contains(r#""sitekey":"key-1""#));
        assert!(page.contains(r#""rqdata":"data""#));
        assert!(!page.contains(SLOT));
    }

    #[test]
    fn service_defaults_to_hcaptcha() {
        assert!(render(&challenge(None, Some("k"), None)).is_ok());
    }

    #[test]
    fn refuses_what_it_cannot_render() {
        assert!(render(&challenge(Some("recaptcha"), Some("k"), None)).is_err());
        assert!(render(&challenge(Some("hcaptcha"), None, None)).is_err());
    }

    #[test]
    fn challenge_cannot_close_the_script() {
        let page = render(&challenge(None, Some("k"), Some("</script><b>"))).unwrap();
        assert!(!page.contains("</script><b>"));
        assert!(page.contains("\\u003c/script>\\u003cb>"));
    }
}
