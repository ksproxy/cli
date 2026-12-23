//! src/start-screen/connect.js: the lines of the page of the key c: what a browser, an agent on this machine and one on
//! another machine need to connect to this start. The one place of the screen that shows the address of the web page.

use ksp_base::js;

const LABEL_WIDTH: usize = 16;

/// `web` is the address of the page of `--view`, `ended` once that page has ended by itself, or None without one;
/// `local` the command for an agent on this machine; `serves` the flags of expose for the projects of this start.
pub fn connect_lines(web: Option<&str>, local: Option<&str>, serves: &str) -> Vec<String> {
    let labelled = |label: &str, text: &str| format!(" {}{text}", js::pad_end(label, LABEL_WIDTH, " "));
    vec![
        labelled("Web page:", web.unwrap_or("none (start with --view)")),
        labelled("This machine:", local.unwrap_or("null")),
        labelled(
            "Other machines:",
            &format!("ksproxy expose {serves} --listen HOST:PORT   in a second terminal"),
        ),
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

    const OTHERS: &str = " Other machines: ksproxy expose --all --listen HOST:PORT   in a second terminal";

    #[test]
    fn the_web_page_this_machine_and_other_machines() {
        let web = Some("http://127.0.0.1:52144/#k=4fa9");
        assert_eq!(
            connect_lines(web, Some("ksproxy mcp-template claude"), "--all"),
            [
                " Web page:       http://127.0.0.1:52144/#k=4fa9",
                " This machine:   ksproxy mcp-template claude",
                OTHERS
            ]
        );
    }

    #[test]
    fn without_view_and_after_the_page_ended() {
        let first = |web| connect_lines(web, Some("x"), "--all").swap_remove(0);
        assert_eq!(first(None), " Web page:       none (start with --view)");
        assert_eq!(first(Some("ended")), " Web page:       ended");
        // Nothing told of this machine yet: the word of Node.
        assert_eq!(connect_lines(None, None, "--all")[1], " This machine:   null");
    }

    #[test]
    fn the_flags_of_the_projects_of_this_start() {
        for serves in ["--all-projects --all", "--project shop --all"] {
            let expected =
                format!(" Other machines: ksproxy expose {serves} --listen HOST:PORT   in a second terminal");
            assert_eq!(connect_lines(None, Some("x"), serves)[2], expected);
        }
    }
}
