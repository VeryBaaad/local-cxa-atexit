# local-cxa-atexit

`local-cxa-atexit` provides a private implementation of the Itanium C++ ABI
`__cxa_atexit` and `__cxa_finalize` entry points for Rust Zygisk modules.

Android's bionic implementation stores registrations in a process-wide table.
That table remains observable after a Zygisk module is unloaded, which lets a
module's C++ static destructor registrations identify the module. This crate
keeps registrations in a table owned by the loaded DSO and invokes them in
reverse registration order during finalization.

The crate is deliberately a small `rlib`. It does not expose a second C++
runtime and does not replace libc globally. A final Rust `cdylib` links the
crate's ABI definitions into itself. Call `ensure_linked()` once from the
module's load callback so Cargo keeps the object file in the final DSO:

```toml
[dependencies]
local-cxa-atexit = { git = "https://github.com/VeryBaaad/local-cxa-atexit", rev = "<commit>" }
```

```rust
fn on_load() {
    local_cxa_atexit::ensure_linked();
    // Register the rest of the module here.
}
```

`__cxa_atexit` accepts the standard callback, argument, and DSO parameters and
returns `0` on registration or `-1` for a null callback/allocation failure.
`__cxa_finalize` accepts the DSO parameter for ABI compatibility and finalizes
the private table. A destructor is removed before invocation, and registrations
made by a destructor are run before older remaining entries. Callback panics
are caught so they cannot unwind across the C ABI boundary.

The API is intended for Android `arm64-v8a` and `x86_64` Zygisk DSOs. Host
builds and tests are supported so the table behavior can be checked without a
device.

## Source and license

The ABI behavior and private table design follow the public description in
[5ec1cff/local_cxa_atexit_finalize_impl](https://github.com/5ec1cff/local_cxa_atexit_finalize_impl),
commit `b269136606d6f230089fbf47a0b219f7f2ccef3c`. That repository's
`atexit.cpp` carries the Android Open Source Project copyright and BSD-style
notice from bionic. This crate is a Rust implementation of the public ABI
behavior; it does not compile or copy the upstream C++ source. See [NOTICE](NOTICE)
for the attribution record and [LICENSE](LICENSE) for the Apache License 2.0
terms used by this repository.
