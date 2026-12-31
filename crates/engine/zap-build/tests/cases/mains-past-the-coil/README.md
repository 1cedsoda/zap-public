# Mains copper past the pin of a coil, and every check is green

The first layout of `examples/boards/mains-relay`, rebuilt from its edits; the track is the same as then.

The arms of the slot begin at x = 44.5 mm. The mains track `to_contact` (3 mm wide, bottom) comes down at x = 42 mm and
passes the pin `coil_a` of the 5 V side at (48, 21) mm: 3.25 mm from edge to edge, with board all the way. In the
repaired board the least gap is 3.25 mm too, but across the slot, whose arms reach to x = 39.5 mm. So a check that measures only
the straight gap cannot tell the two apart; one of the creepage along the surface can.

To run it, copy `examples/boards/mains-relay` with `examples/boards/shop` beside it, put `main.pcb.zap` in `src/` and `route.toml`
in as `zap.lock/route/Main.toml`. On 2026-12-28 `zap check --deny-warnings`, `zap drc --deny-warnings`, the export,
`tools/copper_check.py` and `tools/fab_check.py` found nothing.
