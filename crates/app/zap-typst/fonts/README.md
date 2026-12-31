# Fonts of documents

What `zap-typst` sets text in, so a document looks the same on every machine. Fonts of the system are never used.

| Files | What for | License |
| --- | --- | --- |
| `LibertinusSerif-*` | the default of Typst | SIL OFL 1.1, `LibertinusSerif-OFL.txt` |
| `NewCMMath-Regular` | formulas | GUST Font License 1.0, `NewCMMath-GUST.txt` |
| `DejaVuSansMono` | raw text, the default of Typst | Bitstream Vera and public domain, `DejaVu-LICENSE.txt` |
| IBM Plex Sans and Mono, from `crates/ui/zap-ui/assets/fonts` | the package `@zap/doc` and the drawings | SIL OFL 1.1, `IBMPlex-OFL.txt` there |
| Noto Sans SC (a subset), from `crates/app/zap-web/fonts` | Chinese | SIL OFL 1.1, `OFL.txt` there |

The first three rows are copied from `typst-assets` 0.15.1, and the license files are the parts of its `NOTICE` about
them. Its feature `fonts` stays off: it would also embed `NewCM10-Regular`, which is under the GPL.
