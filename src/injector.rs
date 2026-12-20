use crate::detector::Session;
use log::{debug, warn};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Inject a Unicode character into the focused application.
///
/// Uses synthetic input events (xdotool / wtype) which bypass our evdev
/// grab and reach the compositor / X server directly.
pub fn inject(ch: char, session: &Session) -> bool {
    let s: String = ch.into();

    if *session == Session::Wayland {
        let is_gnome = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_lowercase()
            .contains("gnome");

        if !is_gnome {
            if !ch.is_ascii() && focused_app_drops_wtype() && try_paste(&s) {
                return true;
            }
            if try_wtype(&s) {
                return true;
            }
            debug!("wtype failed, trying ydotool");
        }
        if try_ydotool(&s) {
            return true;
        }
        debug!("ydotool failed, falling back to xdotool");
    }

    // X11 or XWayland fallback
    if try_xdotool(&s) {
        return true;
    }

    warn!("All injection methods failed for {:?}", ch);
    false
}

fn try_wtype(s: &str) -> bool {
    match Command::new("wtype").arg(s).status() {
        Ok(st) if st.success() => true,
        Ok(st) => {
            debug!("wtype exited with {st}");
            false
        }
        Err(e) => {
            debug!("wtype not available: {e}");
            false
        }
    }
}

/// Electron apps on sway (Discord) silently drop wtype keysyms that are not in
/// the real keymap, so non-ASCII must be pasted there instead.
fn focused_app_drops_wtype() -> bool {
    // shortcut: hardcoded app list, sway/i3 only; make it configurable if more apps need it.
    Command::new("swaymsg")
        .arg(r#"[app_id="^(com\.discordapp\.Discord|discord)$" con_id=__focused__] nop"#)
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|st| st.success())
}

/// Paste `s` with Ctrl+V, then restore the previous clipboard.
fn try_paste(s: &str) -> bool {
    // shortcut: only a text clipboard is restored; images etc. are replaced by `s`.
    let saved = Command::new("wl-paste")
        .args(["-n", "-t", "text"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout);

    let pasted = Command::new("wl-copy").args(["-n", "--", s]).status().is_ok_and(|st| st.success())
        && Command::new("wtype").args(["-M", "ctrl", "v", "-m", "ctrl"]).status().is_ok_and(|st| st.success());
    if !pasted {
        debug!("clipboard paste failed");
    }

    // The app reads the clipboard asynchronously; restoring too early pastes the old content.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let Some(text) = saved else { return };
        if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&text);
            }
            let _ = child.wait();
        }
    });
    pasted
}

fn try_ydotool(s: &str) -> bool {
    // ydotool uses uinput, works on GNOME Wayland and other compositors that
    // don't support zwp_virtual_keyboard_v1 (required by wtype).
    // Requires the ydotoold daemon to be running.
    match Command::new("ydotool").args(["type", "--", s]).output() {
        Ok(out) if out.status.success() => {
            // ydotool exits 0 even when ydotoold isn't running, printing
            // "ydotoold backend unavailable" to stderr. Treat that as failure.
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.contains("unavailable") {
                debug!("ydotool: ydotoold not running");
                return false;
            }
            true
        }
        Ok(out) => {
            debug!("ydotool exited with {}", out.status);
            false
        }
        Err(e) => {
            debug!("ydotool not available: {e}");
            false
        }
    }
}

fn try_xdotool(s: &str) -> bool {
    match Command::new("xdotool")
        .args(["type", "--clearmodifiers", "--delay", "0", "--", s])
        .status()
    {
        Ok(st) if st.success() => true,
        Ok(st) => {
            debug!("xdotool exited with {st}");
            false
        }
        Err(e) => {
            debug!("xdotool not available: {e}");
            false
        }
    }
}
