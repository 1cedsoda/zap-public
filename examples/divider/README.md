# divider

The smallest design with a board: a voltage divider from two resistors between the ports `vin` and `gnd`, its middle at
`vout`, an `assert` on the ratio, two placements, one route.

`crates/app/zap/tests/api_three_ways.rs` makes the three files of `Main` in the two other ways as well, byte for byte: by
hand, from the requests the UI sends (`ops/hand.jsonl`, one `zap_protocol::Request` per line), and as an agent through MCP.
So `main.zap` is written as the editor writes it, with a comment over each group and `connect` statements.

```sh
zap check    # 0 errors, 0 warnings
zap build    # out/divider.netlist
zap export   # out/fab, out/divider-fab.zip: what a fabricator takes
```

`zap.lock` keeps the wire that `zap solve` routed and the resistor that `zap lock` chose. Without it the export makes the same
board, with a parts list that names no manufacturer.
