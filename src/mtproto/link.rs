/// Extracts the slug from a conference deep link
/// (`t.me/call/<slug>`/`https://t.me/call/<slug>` or `tg://call?slug=<slug>`,
/// per <https://core.telegram.org/api/links#conference-links>). Returns
/// `None` for anything else - not a validity check beyond shape, the slug
/// itself is only proven valid once you actually join with it.
pub fn parse_conference_link(link: &str) -> Option<String> {
    let link = link.trim();
    if let Some(rest) = link
        .strip_prefix("tg://call?")
        .or_else(|| link.strip_prefix("tg:call?"))
    {
        for pair in rest.split('&') {
            if let Some(slug) = pair.strip_prefix("slug=") {
                return Some(slug.to_string());
            }
        }
        return None;
    }
    let without_scheme = link
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    for host in ["t.me/call/", "telegram.me/call/", "telegram.dog/call/"] {
        if let Some(rest) = without_scheme.strip_prefix(host) {
            let slug = rest.split(['?', '#']).next().unwrap_or(rest);
            if !slug.is_empty() {
                return Some(slug.to_string());
            }
        }
    }
    None
}
