# KiCad import fixtures

Small hand-written files (`hier/`, `small.kicad_pcb`) exercise single features. `altium/` has two libraries that the tests
of `altium::library` make (`ZAP_BLESS=1`). `projects/` holds three
open-source KiCad projects, copied unchanged (schematic, board, project file and, where the repository has
them, KiCad's own copper Gerbers from its release zip) to test the import end to end
(`crates/app/zap/tests/kicad_import.rs`). All three are under the MIT license; each directory keeps its
`LICENSE`.

| Directory | Project | KiCad | Source (commit) | License |
| --- | --- | --- | --- | --- |
| `projects/midi4mister` | MIDI4MiSTer, Kabuki Flux | 9 (pcb 20241229, sch 20250114) | https://github.com/KabukiFlux/MIDI4MiSTer (`ec68313e`) | MIT |
| `projects/scart` | Scart Megadrive 2 12 V cable, Kabuki Flux | 8 (pcb 20240108, sch 20231120) | https://github.com/KabukiFlux/Scart-Megadrive-2-12v-cable (`aac87290`) | MIT |
| `projects/stm32` | STM32 development board, Devnith Wijesinghe | 7 (pcb 20221018, sch 20230121) | https://github.com/devnithw/stm32-devboard (`9c80b74b`) | MIT |
