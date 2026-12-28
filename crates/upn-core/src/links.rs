//! Which links may be handed to the system. Other schemes (`file:`, `ms-*:`,
//! handlers of installed programs) can start programs.

use url::Url;

/// Longer links are not opened: Windows does not take them reliably.
const LONGEST: usize = 2048;

/// The text to give to the system for this link, or none when it must not be
/// opened. Only web and mail links pass.
pub fn external_url(link: &str) -> Option<String> {
    if link.len() > LONGEST {
        return None;
    }
    // The parser drops outer spaces and control characters and lowers the scheme.
    let url = Url::parse(link).ok()?;
    if !matches!(url.scheme(), "https" | "http" | "mailto") {
        return None;
    }
    // Mail programs get the link inside quotes on their command line. The parser
    // leaves quotes in a mail address as they are, which would end the argument
    // and add options of the program.
    let text = url
        .as_str()
        .replace('"', "%22")
        .replace(' ', "%20")
        .replace('\\', "%5C");
    (text.len() <= LONGEST).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links_pass() {
        for link in [
            "",
            "www.example.com",
            "//server/share",
            r"\\server\share\x.exe",
            r"C:\Windows\System32\calc.exe",
            "file:///C:/Windows/System32/calc.exe",
            "FILE://server/share/x.exe",
            "smb://server/share",
            "ms-msdt:/id PCWDiagnostic",
            "ms-settings:display",
            "search-ms:query=x&crumb=location:%5C%5Cserver",
            "javascript:alert(1)",
            "data:text/html,x",
            "vbscript:x",
            "steam://run/1",
            "tauri://localhost/",
            "%68ttps://example.com",
            "https ://example.com",
            "https://",
        ] {
            assert_eq!(external_url(link), None, "{link}");
        }
    }

    #[test]
    fn what_passes_is_normalised_and_cannot_leave_its_quotes() {
        let pass = |link: &str| external_url(link).expect(link);
        assert_eq!(
            pass("  \u{1}HTTPS://Example.com/a b \n"),
            "https://example.com/a%20b"
        );
        assert_eq!(pass("ht\ttp://example.com/\r\n"), "http://example.com/");
        assert_eq!(pass("MailTo:a@b.org"), "mailto:a@b.org");
        // Would add a switch to the command line of a mail program.
        assert_eq!(
            pass(r#"mailto:a@b.org" /a "C:\x"#),
            "mailto:a@b.org%22%20/a%20%22C:%5Cx"
        );
        for link in [
            r#"https://example.com/"&calc "?q="&calc #"&calc \"#,
            "mailto:a@b.org?subject=\"x\"\u{0}\\",
        ] {
            let text = pass(link);
            assert!(!text.contains(['"', ' ', '\\']), "{text}");
            assert!(text.chars().all(|c| c.is_ascii_graphic()), "{text}");
        }
        let long = |length: usize| format!("https://a.io/{}", "x".repeat(length - 13));
        assert!(external_url(&long(LONGEST)).is_some());
        assert_eq!(external_url(&long(LONGEST + 1)), None);
        // Grows past the limit when written out.
        let grows = format!("https://a.io/{}", "é".repeat(500));
        assert_eq!(external_url(&grows), None);
    }
}
