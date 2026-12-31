# Meander antenna

A printed monopole for 2.4 GHz whose copper is computed by a WebAssembly module (spec section 6.7).

- `gen/`: the module's source, an ordinary Rust crate on `zap-guest`.
- `lib/antenna.wasm`: the module, committed. `build.sh` rebuilds it and prints its checksum, which the
  `extern module` declaration states; `crates/app/zap-wasm/tests/antenna.rs` holds the checksum and the hash of the
  geometry it makes, and must change with it.

`MeanderAntenna` takes the frequency `f0`, a `path` from the feed to the end, the `width` of the copper, the `pitch` of
the turns, how far they may `reach` across, and the board's `stackup`. It returns copper on the top layer, a keepout on
all layers below, and the values `f_est`, `length` and `depth`.

`f_est` is a textbook approximation (`gen/src/resonance.rs` states the formula), not a field solution. Measure or
simulate before you produce.

- `src/main.zap`: the declaration and a board with one antenna. It asserts that `f_est` is within 2 % of `f0`.
- `src/main.pcb.zap`: puts the four-layer stackup into force; `with stackup:` only hands it to the module.
- `src/contexts.zap`: the fab that makes the four layers.- `zap.toml`: `[trust]` has the checksum of the module. Without it the module does not run and nothing is built.

```sh
zap check
zap build    # out/antenna.netlist
zap export   # out/fab, out/antenna-fab.zip
```

`crates/app/zap/tests/modules.rs` builds the project through the command line, the editor server and the language server
and compares the hash of the copper and the keepout.
