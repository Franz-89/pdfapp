//! The signals that end the app from outside.
//!
//! GLib hears them, and its handler does very little. But it runs on the small stack that Rust gives to each
//! thread for when the usual one is full, and one signal can interrupt another there. What the system writes for
//! each depends on the processor: where the registers are large there is no room for three, or not even for two,
//! and then it kills the app. The system can send two at once at the end of a session, and nothing would be saved.

use std::mem::MaybeUninit;
use std::ptr::null;

/// Lets the handlers of these signals run on the usual stack, one at a time.
///
/// GLib installs a handler with the first source for a signal and takes it away with the last: call this after
/// the first, and again if they are all removed.
pub fn give_room(signals: &[i32]) {
    for &signal in signals {
        let mut action = MaybeUninit::<libc::sigaction>::uninit();
        // SAFETY: the system fills `action` when it answers zero, and only then it is read. The handler stays
        // the one that GLib has installed: only where it runs, and what waits for it, is different.
        unsafe {
            if libc::sigaction(signal, null(), action.as_mut_ptr()) != 0 {
                continue;
            }
            let mut action = action.assume_init();
            action.sa_flags &= !libc::SA_ONSTACK;
            libc::sigfillset(&raw mut action.sa_mask);
            libc::sigaction(signal, &raw const action, std::ptr::null_mut());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether it runs on the small stack, whether another signal can interrupt it, and which handler it is.
    fn found(signal: i32) -> (bool, bool, usize) {
        let mut action = MaybeUninit::<libc::sigaction>::uninit();
        // SAFETY: as above.
        unsafe {
            assert_eq!(libc::sigaction(signal, null(), action.as_mut_ptr()), 0);
            let action = action.assume_init();
            let is_held = libc::sigismember(&raw const action.sa_mask, libc::SIGHUP) == 1;
            (
                action.sa_flags & libc::SA_ONSTACK != 0,
                !is_held,
                action.sa_sigaction,
            )
        }
    }

    #[test]
    fn glib_keeps_what_it_is_given() {
        // One that nothing else here uses.
        let signal = libc::SIGUSR1;
        let hear = || glib_unix::unix_signal_add_local(signal, || gtk::glib::ControlFlow::Continue);
        let first = hear();
        let (on_small, can_be_interrupted, handler) = found(signal);
        assert!(on_small && can_be_interrupted, "GLib no longer needs this");
        give_room(&[signal]);
        assert_eq!(found(signal), (false, false, handler));
        // Another who hears it comes and goes.
        hear().remove();
        assert_eq!(found(signal), (false, false, handler));
        first.remove();
        assert_eq!(found(signal).2, libc::SIG_DFL);
    }
}
