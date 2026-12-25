# tapestry-plugin-state

**Store a plugin's own state, not the wrapping that a host puts around it.**

A desktop host often saves a plugin's state inside something else: the header of an `.fxp` preset, a plugin framework's wrapper, or the property list of an Audio Unit. The same plugin in a browser wants only its own bytes. This crate takes the wrapping off, so that a project keeps one state that opens in both.

Part of [Tapestry](https://github.com/signalsandsorcery/tapestry-session-model), the project storage of [Signals & Sorcery](https://signalsandsorcery.com/). `no_std`, no dependencies, no unsafe code.

```rust
use tapestry_plugin_state::{Framing, normalize};

// "VC2!", the size of what follows (3), the plugin's own bytes, and data of the wrapper behind them.
let saved = b"VC2!\x03\0\0\0abc...";
let state = normalize(saved);
assert_eq!(state.payload, b"abc");
assert_eq!(state.framing, Framing::Wrapped { preamble: 8 });

// Bytes without a wrapping that it knows come back as they are.
assert_eq!(normalize(b"abc").payload, b"abc");
```

For the state of an Audio Unit as a Mac host saves it, use `normalize_host_state` with `HostContainer::AuPlist`.

- **It never fails.** What it does not know, it gives back whole. It does not guess where a plugin's data ends.
- **It never allocates.** The result is a slice of your bytes.
- **It does not read the state itself.** It only says whether the bytes begin with a complete `sub3` patch, the container that Surge XT uses.

**Status** · New (0.1.0). Until 1.0 a release may change the interface.

MIT.
