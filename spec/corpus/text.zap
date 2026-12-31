// --- case: ok
// Titles as a literal, a key, inline translations and a key with one; tables by key and by source text.
use std::i18n::{Text, tr, text}
use std::electrical::*

component Reg() title text("Regulator", zh: "稳压器") {
  port en: Net is Input title "Enable"
  port vin: Net title tr("pin.vin")
  port pg: Net title tr("pin.pg", zh: "电源良好")
}
translations En: en for project {
  pin.vin = "Input"
  pin.pg = "Power good"
  net.main = "Main net"
  msg.open = "{part}: {n} pins open"
}
translations Zh: zh for project {
  "Enable" = "使能"
  pin.vin = "输入"
  net.main = "主网络"
  msg.open = "{part}：{n} 个引脚未连接"
}
let message = tr("msg.open", part: "u1", n: 3)

// --- case: duplicate_key
translations En: en for project {
  pin.a = "A"
  pin.a = "B" //~ error i18n.duplicate_key
}

// --- case: placeholders
// A translation names the placeholders of the source text.
translations En: en for project {
  msg.open = "{part}: open"
}
translations Zh: zh for project {
  msg.open = "{teil}：未连接" //~ error i18n.placeholder
}

// --- case: unknown_key
use std::i18n::tr
let t = tr("pin.nowhere") //~ warning i18n.unknown_key

// --- case: arguments
// A call gives every placeholder of its text.
use std::i18n::tr
translations En: en for project { msg.open = "{part}: {n} open" }
let t = tr("msg.open", part: "u1") //~ error i18n.placeholder

// --- case: untranslated
// A project with a table for a language wants every text in it. An inline translation counts, a table for something
// else does not.
use std::i18n::{tr, text}
use std::electrical::*
component Reg() title text("Regulator", zh: "稳压器") {
  port en: Net title "Enable" //~ info i18n.untranslated
  port vin: Net title tr("pin.vin") //~ info i18n.untranslated
  port out: Net title "Output"
}
translations En: en for project {
  pin.vin = "Input"
  net.main = "Main net" //~ info i18n.untranslated
}
translations Zh: zh for project {
  "Output" = "输出"
}
translations Fr: fr for std {
  port.vcc = "Alimentation"
}

// --- case: not_data
translations En: en for project {
  assert true //~ error kind.body
}
