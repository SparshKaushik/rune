//! Windows: the system's ISpellChecker for the user's language (US English when Windows has
//! no checker for it), which knows the words the user added to their dictionary.

use ::windows::Win32::Foundation::S_OK;
use ::windows::Win32::Globalization::{CORRECTIVE_ACTION_NONE, GetUserDefaultLocaleName, ISpellChecker, ISpellCheckerFactory, ISpellingError, SpellCheckerFactory};
use ::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use ::windows::core::{PCWSTR, PWSTR};

use super::Backend;

struct Win(ISpellChecker);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(super) fn checker() -> Option<Box<dyn Backend>> {
    // SAFETY: COM calls on this thread, which keeps any apartment it already joined; the
    // strings outlive the calls that read them.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut name = [0u16; 85];
        let len = GetUserDefaultLocaleName(&mut name);
        let user = (len > 1).then(|| String::from_utf16_lossy(&name[..len as usize - 1]));
        let tag = user.into_iter().chain(["en-US".to_owned()]).find(|tag| {
            let tag = wide(tag);
            factory.IsSupported(PCWSTR(tag.as_ptr())).is_ok_and(|on| on.as_bool())
        })?;
        let tag = wide(&tag);
        let checker = factory.CreateSpellChecker(PCWSTR(tag.as_ptr())).ok()?;
        Some(Box::new(Win(checker)))
    }
}

impl Backend for Win {
    fn correct(&mut self, word: &str) -> bool {
        let word = wide(word);
        // SAFETY: COM calls on the thread that made the checker; `word` outlives them.
        unsafe {
            let Ok(errors) = self.0.Check(PCWSTR(word.as_ptr())) else { return true };
            let mut error: Option<ISpellingError> = None;
            while errors.Next(&mut error) == S_OK {
                if let Some(e) = error.take()
                    && e.CorrectiveAction().is_ok_and(|action| action != CORRECTIVE_ACTION_NONE)
                {
                    return false;
                }
            }
            true
        }
    }

    fn suggest(&mut self, word: &str) -> Vec<String> {
        let word = wide(word);
        let mut out = Vec::new();
        // SAFETY: as in `correct`; each string the enumerator hands over is ours to free.
        unsafe {
            let Ok(list) = self.0.Suggest(PCWSTR(word.as_ptr())) else { return out };
            let mut item = [PWSTR::null()];
            while list.Next(&mut item, None) == S_OK {
                if let Ok(guess) = item[0].to_string() {
                    out.push(guess);
                }
                CoTaskMemFree(Some(item[0].0 as *const _));
            }
        }
        out
    }
}
