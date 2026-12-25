//! src/start-screen/connect.js: the lines of the box of the key a: what a browser, an agent on this machine and one on
//! another machine need to connect to this start. The one place of the screen that shows the address of the web page.
//! Each value has a line of its own, so that it is copied alone.

/// `web` is the address of the page of `--view`, `ended` once that page has ended by itself, or None without one;
/// `local` the command for an agent on this machine; `serves` the flags of expose for the projects of this start.
pub fn connect_lines(web: Option<&str>, local: Option<&str>, serves: &str) -> Vec<String> {
    vec![
        "Web page:".to_owned(),
        format!("  {}", web.unwrap_or("none (start with --view)")),
        String::new(),
        "This machine:".to_owned(),
        format!("  {}", local.unwrap_or("null")),
        String::new(),
        "Other machines:".to_owned(),
        format!("  ksproxy expose {serves} --listen HOST:PORT"),
        "  in a second terminal".to_owned(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksp_base::answers;

    #[test]
    fn connect_lines_answers_as_node() {
        answers::check("start-screen.connect", "connectLines", |args| {
            let part = &args[0];
            let serves = part["serves"].as_str().ok_or("no serves")?;
            Ok(connect_lines(part["web"].as_str(), part["local"].as_str(), serves).into())
        });
    }

    #[test]
    fn each_value_on_a_line_of_its_own() {
        let web = Some("http://127.0.0.1:52144/#k=4fa9");
        assert_eq!(
            connect_lines(web, Some("ksproxy mcp-template claude"), "--all"),
            [
                "Web page:",
                "  http://127.0.0.1:52144/#k=4fa9",
                "",
                "This machine:",
                "  ksproxy mcp-template claude",
                "",
                "Other machines:",
                "  ksproxy expose --all --listen HOST:PORT",
                "  in a second terminal",
            ]
        );
    }

    #[test]
    fn without_view_and_after_the_page_ended() {
        let second = |web| connect_lines(web, Some("x"), "--all").swap_remove(1);
        assert_eq!(second(None), "  none (start with --view)");
        assert_eq!(second(Some("ended")), "  ended");
        // Nothing told of this machine yet: the word of Node.
        assert_eq!(connect_lines(None, None, "--all")[4], "  null");
    }

    #[test]
    fn the_flags_of_the_projects_of_this_start() {
        for serves in ["--all-projects --all", "--project shop --all"] {
            let expected = format!("  ksproxy expose {serves} --listen HOST:PORT");
            assert_eq!(connect_lines(None, Some("x"), serves)[7], expected);
        }
    }
}
