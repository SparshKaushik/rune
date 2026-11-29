//! macOS: AppKit's shared NSSpellChecker, which follows the languages the user set and guesses
//! which one a word is in, and knows the words the user taught it.

use objc2::msg_send;
use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSRange, NSString};

use super::Backend;

struct Mac;

pub(super) fn checker() -> Option<Box<dyn Backend>> {
    AnyClass::get("NSSpellChecker").map(|_| Box::new(Mac) as Box<dyn Backend>)
}

/// `[NSSpellChecker sharedSpellChecker]`.
fn shared() -> *mut AnyObject {
    let Some(class) = AnyClass::get("NSSpellChecker") else { return std::ptr::null_mut() };
    // SAFETY: a class method taking nothing and returning the process's shared instance.
    unsafe { msg_send![class, sharedSpellChecker] }
}

impl Backend for Mac {
    fn correct(&mut self, word: &str) -> bool {
        autoreleasepool(|_| {
            let checker = shared();
            if checker.is_null() {
                return true;
            }
            let word = NSString::from_str(word);
            // SAFETY: `checkSpellingOfString:startingAt:` takes an NSString and an NSInteger and
            // returns the first misspelling's range, empty when there is none.
            let bad: NSRange = unsafe { msg_send![checker, checkSpellingOfString: &*word, startingAt: 0isize] };
            bad.length == 0
        })
    }

    fn suggest(&mut self, word: &str) -> Vec<String> {
        autoreleasepool(|_| {
            let checker = shared();
            if checker.is_null() {
                return Vec::new();
            }
            let string = NSString::from_str(word);
            let range = NSRange::new(0, word.encode_utf16().count());
            let language: *mut AnyObject = std::ptr::null_mut();
            // SAFETY: `guessesForWordRange:inString:language:inSpellDocumentWithTag:` takes a
            // range, an NSString, a nil language (the checker's own) and a tag, and returns an
            // NSArray of NSStrings or nil.
            let guesses: *mut AnyObject = unsafe {
                msg_send![checker, guessesForWordRange: range, inString: &*string, language: language, inSpellDocumentWithTag: 0isize]
            };
            if guesses.is_null() {
                return Vec::new();
            }
            // SAFETY: `guesses` is an NSArray of NSStrings, alive for this pool.
            unsafe {
                let count: usize = msg_send![guesses, count];
                (0..count)
                    .filter_map(|i| {
                        let guess: *mut AnyObject = msg_send![guesses, objectAtIndex: i];
                        (!guess.is_null()).then(|| (*guess.cast::<NSString>()).to_string())
                    })
                    .collect()
            }
        })
    }
}
