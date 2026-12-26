//! The numbers that apps put on their buttons in the taskbar, such as unread messages.
//!
//! An app hands Windows a small picture for its button and a text that says what it means: "9 notifications". Windows
//! has no way to ask for them, but its taskbar tells them to screen readers, and it keeps doing so while it is hidden.

use std::collections::HashMap;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW};
use windows::core::{Interface, PCWSTR, Result, w};

use super::apps;

/// One look takes the taskbar about 10 ms.
const PAUSE: Duration = Duration::from_millis(1500);

/// The number on the button of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    /// The name under which the taskbar knows the app, in small letters.
    app: String,
    /// The program behind that name, if the start menu knows it.
    target: Option<String>,
    pub number: u32,
}

impl Count {
    /// Whether this is the number of the app that Orchard knows as `id`.
    pub fn is_of(&self, id: &str) -> bool {
        let id = id.to_lowercase();
        if self.app == id || self.target.as_ref() == Some(&id) {
            return true;
        }
        if apps::is_packaged(&self.app) || apps::is_packaged(&id) {
            return false;
        }
        match self.app.split_once('}') {
            // "{the folder for programs}\Happ\Happ.exe"
            Some((_, rest)) if rest.starts_with('\\') => id.ends_with(rest),
            // "com.squirrel.Discord.Discord"
            _ => self.app.rsplit('.').next() == Some(&apps::stem(&id)),
        }
    }
}

/// The number in a text such as "9 notifications" or "Непрочитанных: 12". A share like "40 %" is none.
fn number_in(text: &str) -> u32 {
    let Some(from) = text.find(|c: char| c.is_ascii_digit()) else { return 0 };
    let rest = &text[from..];
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let after = rest[end..].trim_start_matches([' ', '\u{a0}']);
    let part_of_a_word = text[..from].chars().next_back().is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ':'));
    let mut next = rest[end..].chars();
    let goes_on = matches!(next.next(), Some(':' | '.' | ',')) && next.next().is_some_and(|c| c.is_ascii_digit());
    if part_of_a_word || goes_on || after.starts_with('%') { 0 } else { rest[..end].parse().unwrap_or(0) }
}

/// Starts a thread that looks at the taskbar and calls `tell` with what is new until that returns `false`.
pub fn start(tell: impl Fn(Vec<Count>) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(mut reader) = Reader::new() else { return };
        let mut last = Vec::new();
        loop {
            // While Explorer starts anew there is nothing to read: the numbers stay until it is back.
            if let Ok(now) = reader.look()
                && now != last
            {
                last = now.clone();
                if !tell(now) {
                    return;
                }
            }
            std::thread::sleep(PAUSE);
        }
    });
}

struct Reader {
    ui: IUIAutomation,
    buttons: IUIAutomationCondition,
    wanted: IUIAutomationCacheRequest,
    targets: HashMap<String, Option<String>>,
}

impl Reader {
    fn new() -> Result<Reader> {
        unsafe {
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // An Explorer that hangs must not hold this thread for the usual 20 seconds.
            ui.SetConnectionTimeout(2000)?;
            ui.SetTransactionTimeout(2000)?;
            let ui: IUIAutomation = ui.cast()?;
            let buttons = ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("Taskbar.TaskListButtonAutomationPeer"))?;
            let wanted = ui.CreateCacheRequest()?;
            wanted.AddProperty(UIA_AutomationIdPropertyId)?;
            wanted.AddProperty(UIA_HelpTextPropertyId)?;
            Ok(Reader { ui, buttons, wanted, targets: HashMap::new() })
        }
    }

    fn look(&mut self) -> Result<Vec<Count>> {
        let mut all = Vec::new();
        unsafe {
            let bar = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null())?;
            // Asked for its contents a hidden window names none, but the one inside that draws them does.
            let inside: HWND = FindWindowExW(Some(bar), None, w!("Windows.UI.Composition.DesktopWindowContentBridge"), PCWSTR::null())?;
            let found = self.ui.ElementFromHandle(inside)?.FindAllBuildCache(TreeScope_Subtree, &self.buttons, &self.wanted)?;
            for i in 0..found.Length()? {
                let button = found.GetElement(i)?;
                let number = number_in(&button.CachedHelpText()?.to_string());
                let name = button.CachedAutomationId()?.to_string();
                let app = name.strip_prefix("Appid: ").unwrap_or(&name).to_lowercase();
                if number > 0 {
                    let target = self.targets.entry(app.clone()).or_insert_with(|| apps::target_of(&app).map(|t| t.to_lowercase())).clone();
                    all.push(Count { app, target, number });
                }
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_numbers_count() {
        let all = [
            ("9 notifications", 9),
            ("0 непрочитанных уведомлений", 0),
            ("Непрочитанных: 12", 12),
            ("(3)", 3),
            ("99+ messages", 99),
            ("Unread messages", 0),
            ("40% done", 0),
            ("Загружено 40 %", 0),
            ("Встреча в 12:30", 0),
            ("version 1.2", 0),
            ("3.", 3),
            ("v2", 0),
            ("", 0),
            ("99999999999", 0),
        ];
        for (text, n) in all {
            assert_eq!(number_in(text), n, "{text}");
        }
    }

    #[test]
    fn numbers_find_their_apps() {
        let of = |app: &str, target: Option<&str>| Count { app: app.to_lowercase(), target: target.map(str::to_lowercase), number: 1 };
        assert!(of("com.squirrel.Discord.Discord", Some("C:\\Users\\a\\AppData\\Local\\Discord\\Update.exe")).is_of("c:\\users\\a\\appdata\\local\\discord\\app-1.0\\discord.exe"));
        assert!(of("{6D809377-6AF0-444B-8957-A3773F02200E}\\FlyFrogLLC\\Happ\\Happ.exe", None).is_of("c:\\program files\\flyfrogllc\\happ\\happ.exe"));
        assert!(of("Telegram.TelegramDesktop", Some("D:\\Telegram\\Telegram.exe")).is_of("d:\\telegram\\telegram.exe"));
        assert!(of("OpenAI.Codex_2p2nqsd0c76g0!App", None).is_of("OpenAI.Codex_2p2nqsd0c76g0!App"));
        // A site that Edge shows as an app is not Edge.
        assert!(!of("Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App:MSEdge._pin_x", None).is_of("c:\\program files\\edge\\msedge.exe"));
        assert!(!of("com.squirrel.slack.slack", None).is_of("c:\\x\\discord.exe"));
    }

    /// Prints what the taskbar of this computer says: `cargo test --lib -- --ignored --nocapture what_the_taskbar_says`.
    #[test]
    #[ignore]
    fn what_the_taskbar_says() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut r = Reader::new().unwrap();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            println!("{:?} in {:?}", r.look(), t.elapsed());
        }
    }
}
