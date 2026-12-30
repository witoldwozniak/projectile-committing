//! Why a page can't be shown, in words that say what to do. What the browser says itself stands behind "More".

use browser_pane::{Fault, Net};
use look::{Look, space, text};
use rune::{El, Tx, row};

use crate::{DisplayHost, frame};

/// A title and what it means.
pub type Says = (&'static str, String);

/// `why` is Chromium's name for it, such as `ERR_TIMED_OUT`, or `page_crashed`.
pub fn of_page(why: &str) -> Says {
    let has = |names: &[&str]| names.iter().any(|name| why.contains(name));
    let (title, words) = if why == "page_crashed" {
        (
            "This page stopped",
            "Something in it went wrong, or it needed too much memory. What you typed in it may be lost.",
        )
    } else if has(&["CERT_DATE"]) {
        (
            "This page may not be safe",
            "The proof that this is the real site has run out, or the clock of this computer is wrong. Look at the clock \
             first. Don't type a password on this page.",
        )
    } else if has(&["SSL_PROTOCOL_ERROR", "SSL_VERSION"]) {
        (
            "The site has no safe connection",
            "It doesn't understand \"https\". If it is a page of your own, try the address with \"http\" instead.",
        )
    } else if has(&["CERT_", "SSL_"]) {
        (
            "This page may not be safe",
            "The site can't prove that it is the real one, so somebody could read what you type there. If it is a page of \
             your own, open it in your browser, where you can allow it.",
        )
    } else if has(&["INTERNET_DISCONNECTED", "NETWORK_CHANGED"]) {
        ("There is no internet", "Look at the connection of this computer, then try again.")
    } else if has(&["NAME_NOT_RESOLVED"]) {
        (
            "There is no site at this address",
            "Look whether it is written right, and whether this computer has internet.",
        )
    } else if has(&["CONNECTION_REFUSED"]) {
        (
            "Nothing answers at this address",
            "If it is a page that runs on this computer, start it first, then try again.",
        )
    } else if has(&["TIMED_OUT", "CONNECTION_RESET", "CONNECTION_CLOSED", "EMPTY_RESPONSE", "ADDRESS_UNREACHABLE"]) {
        ("The site doesn't answer", "It may be busy or switched off. Try again in a moment.")
    } else if has(&["TOO_MANY_REDIRECTS"]) {
        (
            "The site only leads in a circle",
            "It sends the browser on again and again. Often signing in there anew helps.",
        )
    } else if has(&["PROXY", "TUNNEL"]) {
        ("The way to the internet is blocked", "The proxy of this computer doesn't let the page through.")
    } else {
        ("The page didn't load", "Something went wrong on the way to the site. Try again in a moment.")
    };
    (title, words.to_owned())
}

/// Why the browser itself can't run.
pub fn of_browser(fault: &Fault) -> String {
    let mb = |bytes: u64| bytes.div_ceil(1_000_000);
    match fault {
        Fault::NotPublished => "There is none for this kind of computer.".to_owned(),
        Fault::Incompatible { .. } => "There is none any more for this version of the app. Update the app.".to_owned(),
        Fault::Unreachable { why: Net::NotFound | Net::TimedOut, .. } => {
            "It has to be downloaded once, and this computer has no internet right now.".to_owned()
        }
        Fault::Unreachable { .. } | Fault::Server { .. } => {
            "It has to be downloaded once, and the site that has it doesn't answer. Try again later.".to_owned()
        }
        Fault::Blocked { .. } | Fault::Unexpected { .. } => {
            "It has to be downloaded once, and this network doesn't let it through. It may want you to sign in first."
                .to_owned()
        }
        Fault::Interrupted { have, total } => {
            format!("The download stopped at {} of {} MB. It goes on from there.", mb(*have), mb(*total))
        }
        Fault::Corrupt | Fault::Untrusted(_) => {
            "What was downloaded isn't what it should be, so it doesn't run here. Try again to download it anew."
                .to_owned()
        }
        Fault::NoSpace { need, free } => {
            format!("It needs {} MB on the disk, and {} MB are free. Make room first.", mb(*need), mb(*free))
        }
        Fault::DiskFull => "The disk is full. Make room first.".to_owned(),
        Fault::NoMemory | Fault::OutOfMemory => {
            "This computer has no memory left for it. Close something else first.".to_owned()
        }
        Fault::Write(_) | Fault::Dirs(_) => "Its files can't be written on this computer.".to_owned(),
        Fault::Busy => "Another app is downloading it right now. Try again in a moment.".to_owned(),
        Fault::Damaged(_) => "Its files were damaged. Try again to download them anew.".to_owned(),
        Fault::Launch(_) | Fault::Prevented(_) | Fault::Exited(_) => "It couldn't be started.".to_owned(),
        Fault::Stopped { .. } => "It ended by itself. \"Try again\" starts it, and your pages load again.".to_owned(),
        Fault::Hung => "It doesn't respond any more. Try again to start it anew.".to_owned(),
    }
}

/// Says it in the place of the page. `raw` is what the browser says itself.
pub fn view<H: DisplayHost>(s: &H, says: &Says, raw: &str, buttons: Vec<El>) -> El {
    let look: &Look = s.look();
    let is_open = s.display().web.more;
    let more = look::button(look, "web-more", if is_open { "Less" } else { "More" })
        .on_press(move |s: &mut H, _: &mut Tx| s.display_mut().web.more = !is_open);
    let buttons = row().flex_wrap().justify_center().gap(space::S).children(buttons).child(more);
    let raw = is_open.then(|| {
        let raw = rune::text(raw.to_owned()).font(text::SMALL).color(look.muted).selectable(true);
        raw.wrap_anywhere().max_w(380.0).align(rune::Align::Center)
    });
    frame::note(look, says.0, &says.1).child(buttons).children(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the browser calls it, nobody has to read that.
    #[test]
    fn no_name_of_the_browser_is_shown() {
        let names = [
            "page_crashed",
            "ERR_CERT_AUTHORITY_INVALID",
            "net::ERR_SSL_PROTOCOL_ERROR",
            "net error -324",
            "ERR_FAILED",
        ];
        for name in
            names.into_iter().chain(["ERR_NAME_NOT_RESOLVED", "ERR_CONNECTION_REFUSED", "ERR_CERT_DATE_INVALID", ""])
        {
            let (title, words) = of_page(name);
            assert!(!format!("{title} {words}").contains(['_', ':']), "{name}: {title} {words}");
        }
        let log = "[1:2:1230/1.2:ERROR:net/socket.cc:121] CreatePlatformSocket() failed";
        for fault in [
            Fault::Stopped { ended: None, stderr: Some(log.into()) },
            Fault::Launch("No such file (os error 2)".into()),
            Fault::Unreachable { host: "example.org".into(), why: Net::Refused },
            Fault::Exited(Some(3)),
        ] {
            let words = of_browser(&fault);
            assert!(!words.contains(['_', ':', '(']) && words.ends_with('.'), "{words}");
        }
    }
}
