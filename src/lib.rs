/*
 * Copyright 2026 VeryBaaad <verybaaad@outlook.com>
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use std::ffi::c_int;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard};

// C++ destructor callback.
type Destructor = unsafe extern "C" fn(*mut c_void);

// One local destructor entry.
#[derive(Clone, Copy)]
struct Entry {
    function: Destructor,
    argument: *mut c_void,
}

// The mutex protects this opaque callback data.
unsafe impl Send for Entry {}
unsafe impl Sync for Entry {}

struct Registry {
    entries: Vec<Option<Entry>>,
}

impl Registry {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry::new());

fn lock_registry() -> MutexGuard<'static, Registry> {
    match REGISTRY.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[inline(never)]
/// Keeps the ABI symbols in the final DSO.
pub fn ensure_linked() {
    let symbols = (
        __cxa_atexit as *const () as usize,
        __cxa_finalize as *const () as usize,
    );
    std::hint::black_box(symbols);
}

/// Adds a destructor to the local table.
///
/// # Safety
///
/// The callback must accept the argument and must not unwind across the ABI.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __cxa_atexit(
    function: Option<Destructor>,
    argument: *mut c_void,
    _dso: *mut c_void,
) -> c_int {
    let Some(function) = function else {
        return -1;
    };

    let mut registry = lock_registry();
    if registry.entries.try_reserve(1).is_err() {
        return -1;
    }
    registry.entries.push(Some(Entry { function, argument }));
    0
}

/// Runs local destructors in reverse order.
///
/// # Safety
///
/// Registered callbacks must remain valid until they run.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __cxa_finalize(_dso: *mut c_void) {
    loop {
        let entry = {
            let mut registry = lock_registry();
            let Some(index) = registry.entries.iter().rposition(Option::is_some) else {
                registry.entries.clear();
                return;
            };
            registry.entries[index].take()
        };

        let Some(entry) = entry else {
            continue;
        };

        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: The callback was registered through this ABI.
            unsafe { (entry.function)(entry.argument) };
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use std::sync::Mutex;

    static CALLS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    unsafe extern "C" fn record(argument: *mut c_void) {
        let value = unsafe { *Box::from_raw(argument.cast::<usize>()) };
        CALLS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(value);
    }

    unsafe extern "C" fn register_during_finalize(argument: *mut c_void) {
        let value = unsafe { *Box::from_raw(argument.cast::<usize>()) };
        CALLS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(value);
        if value == 2 {
            let result = unsafe {
                __cxa_atexit(
                    Some(record),
                    Box::into_raw(Box::new(3usize)).cast(),
                    null_mut(),
                )
            };
            assert_eq!(result, 0);
        }
    }

    fn argument(value: usize) -> *mut c_void {
        Box::into_raw(Box::new(value)).cast()
    }

    fn reset() {
        let mut registry = lock_registry();
        registry.entries.clear();
        CALLS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    fn calls() -> Vec<usize> {
        CALLS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[test]
    fn null_callback_is_rejected() {
        reset();
        let result = unsafe { __cxa_atexit(None, null_mut(), null_mut()) };
        assert_eq!(result, -1);
    }

    #[test]
    fn finalization_is_lifo_and_repeatable() {
        reset();
        unsafe {
            assert_eq!(__cxa_atexit(Some(record), argument(1), null_mut()), 0);
            assert_eq!(__cxa_atexit(Some(record), argument(2), null_mut()), 0);
            __cxa_finalize(null_mut());
            __cxa_finalize(null_mut());
        }
        assert_eq!(calls(), vec![2, 1]);
    }

    #[test]
    fn registrations_during_finalization_run_first() {
        reset();
        unsafe {
            assert_eq!(__cxa_atexit(Some(record), argument(1), null_mut()), 0);
            assert_eq!(
                __cxa_atexit(Some(register_during_finalize), argument(2), null_mut(),),
                0
            );
            __cxa_finalize(null_mut());
        }
        assert_eq!(calls(), vec![2, 3, 1]);
    }

    #[test]
    fn linker_anchor_is_callable() {
        ensure_linked();
    }
}
