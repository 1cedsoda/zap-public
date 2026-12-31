//! The categories of `data/truth/taxonomy.toml`, guessed from the words of a sheet.

use super::sheet::{page_string, title};
use super::site::re;
use regex::Regex;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use zs_extract::PageText;

/// Other keys of the file are for the labels.
#[derive(Clone, Debug, Deserialize)]
pub struct Least {
    pub train: usize,
    pub test: usize,
}

pub struct Category {
    pub id: String,
    pub least: Least,
}

pub fn load(root: &Path) -> Result<Vec<Category>, String> {
    let path = root.join("data/truth/taxonomy.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let tables: BTreeMap<String, BTreeMap<String, Least>> =
        toml::from_str(&text).map_err(|e| format!("taxonomy.toml: {e}"))?;
    let out: Vec<Category> = tables
        .into_values()
        .flatten()
        .map(|(id, least)| Category { id, least })
        .collect();
    for c in &out {
        // Small and large microcontrollers share their words.
        let id = c.id.trim_end_matches("_small").trim_end_matches("_large");
        if !WORDS.iter().any(|(w, _, _)| *w == id) {
            return Err(format!("no words for the category {}", c.id));
        }
    }
    Ok(out)
}

/// A microcontroller with more leads than this is a large one.
const SMALL: u32 = 64;

/// Category, words that name the part itself, words that go with it. The first may be long lists, the second
/// only decides between those the first leaves open.
const WORDS: &[(&str, &str, &str)] = &[
    (
        "resistor_chip",
        r"chip resistors?|(?:thick|thin) film (?:chip )?resistors?|smd resistors?|melf resistor|贴片电阻|厚膜电阻|片式电阻|晶片電阻|角形.{0,8}抵抗器|チップ抵抗器?",
        r"resistors?\b|电阻|電阻|抵抗器|widerst",
    ),
    (
        "resistor_power_shunt_tht",
        r"wire.?wound resistors?|power resistors?|shunts?\b|current sens(?:e|ing) (?:chip )?resistors?|metal (?:film|oxide|foil|plate|strip) (?:film )?resistors?|carbon film resistor|cement resistor|braking resistor|high voltage resistor|axial.{0,12}resistor|foil resistor|precision resistor|low.?ohm[a-z ()-]{0,24}resistors?|分流|绕线电阻|水泥电阻|金属膜|合金电阻|シャント|巻線抵抗|金属皮膜|leistungswiderst|drahtwiderst|präzisionswiderst|messwiderst",
        r"resistors?\b|resistance|电阻|抵抗|widerst",
    ),
    (
        "resistor_network",
        r"resistors? (?:network|array)s?|resistor/capacitor network|(?:thick|thin).film (?:chip )?networks?|voltage dividers?|array (?:chip )?resistors?|(?:network|array) resistors?|chip array|排阻|电阻网络|ネットワーク抵抗|抵抗アレイ|抵抗ネットワーク|widerstandsnetz",
        r"resistors?\b|isolated|bussed",
    ),
    (
        "potentiometer_trimmer",
        r"potentiometers?\b|trimmers\b|trimpot|(?:cermet|turn|carbon|film|square|round|smd|resistive)[a-z -]{0,14} trimmer|trimm(?:er|ing) (?:resistor|potentiometer)|variable resistor|potentiometric|slide pot|电位器|電位器|可调电阻|ポテンショ|可変抵抗|半固定|trimmpot|\bpoti",
        r"\btaper|wiper|rotation",
    ),
    (
        "thermistor_varistor",
        r"thermistors?\b|varistors?\b|\bntc\b|metal oxide var|ptc thermistor|热敏|熱敏|压敏|壓敏|サーミスタ|バリスタ|heißleiter|kaltleiter",
        r"b.?value|zero.power|clamping",
    ),
    (
        "capacitor_ceramic",
        r"ceramic (?:chip |disc |disk )?capacitors?|\bmlccs?\b|multilayer ceramic|chip capacitors?|single.layer capacitor|trimmer capacitor|porcelain capacitor|陶瓷电容|陶瓷電容|贴片电容|積層セラミック|セラミックコンデンサ|keramik.{0,12}kondensator",
        r"capacitors?\b|x7r|\bnp0\b|\bc0g\b|x5r|电容|コンデンサ",
    ),
    (
        "capacitor_electrolytic_polymer_tantalum",
        r"electrolytic|tantalum|polymer (?:aluminum |aluminium |solid )?capacitor|aluminum (?:solid )?capacitor|niobium|电解电容|電解電容|铝电解|钽电容|固态电容|電解コンデンサ|タンタル|アルミ電解|elektrolyt|\belko",
        r"capacitors?\b|ripple current|tan ?δ|\besr\b|电容|コンデンサ",
    ),
    (
        "capacitor_film_supercap",
        r"film capacitors?|polypropylene|polyester|metalli[sz]ed|supercapacitors?|ultracapacitor|double.layer capacitor|\bedlc\b|power capacitor|snubber cap|motor.run|ac filter capacitor|dc.link|mica capacitor|\brc (?:networks?|units?|snubbers?)|マイカコンデンサ|薄膜电容|超级电容|フィルムコンデンサ|電気二重層|folienkondensator|\bmkp\b|\bmks\b|\bfkp\b",
        r"capacitors?\b|电容|コンデンサ|kondensator",
    ),
    (
        "inductor_ferrite",
        r"inductors?\b|ferrite (?:chip )?beads?|chip beads?|ferrite (?:core|toroid|rod|ring)|power chokes?|toroid(?:al)? cores?|powder cores?|iron powder|电感|電感|磁珠|磁环|磁芯|インダクタ|コイル|フェライト|\bspulen?\b|speicherdrossel|ferritkern|ringkern",
        r"inductance|\bdcr\b|saturation current|\bcores?\b|permeability",
    ),
    (
        "transformer_choke",
        r"transformers?\b|common.?mode (?:\w+ )?(?:choke|filter|coil|inductor)s?|line chokes?|current transformer|lan magnetics|isolation magnetics|变压器|變壓器|共模|トランス\b|トランス[^ミ]|コモンモード|transformator|übertrager|\btrafos?\b|netzdrossel|stromkompensiert",
        r"winding|turns ratio|hipot|primary|secondary|leakage inductance",
    ),
    (
        "filter_rf_passive_antenna",
        r"antennas?\b|antennen?|(?:band.?pass|low.?pass|high.?pass|saw|baw|emi|emc|rfi|line|lc|cavity|ceramic|dielectric|notch|power line) filters?|duplexer|diplexer|\bbaluns?\b|attenuators?\b|power (?:splitter|divider)|(?:directional|hybrid|rf|db) couplers?\b|circulator|isolators? .{0,12}ghz|(?:rf|coaxial|ohm|chip) terminations?\b|termination, |天线|天線|滤波器|濾波器|フィルタ|アンテナ|netzfilter|entstörfilter",
        r"insertion loss|return loss|vswr|passband|\bghz\b|\bdbi\b",
    ),
    (
        "crystal_resonator_oscillator",
        r"crystals?\b.{0,12}(?:unit|resonator|oscillator)?|oscillators?\b|resonators?\b|\b(?:t|v|oc|vc|vct)?c?xos?\b|晶体谐振|晶振|石英晶|水晶|発振器|振動子|\bquarz|oszillator",
        r"load capacitance|frequency (?:stability|tolerance)|aging|\bppm\b",
    ),
    (
        "fuse_ptc",
        r"\bfuses?\b|fuse.?links?|resettable|polyswitch|\bpptc\b|\bpolyfuse|保险丝|保險絲|熔断器|自恢复|ヒューズ|sicherung(?:seinsatz|en)?\b",
        r"breaking capacity|time.lag|quick.acting|hold current|trip current|i²t|melting",
    ),
    (
        "tvs_esd_gdt",
        r"\btvs\b|transient voltage|\besd (?:protection|suppress)|gas discharge|\bgdts?\b|surge arrest|surge (?:suppress|protect)|overvoltage protect|thyristor surge|瞬态抑制|静电保护|放电管|サージ|überspannungs",
        r"clamping voltage|stand.?off voltage|peak pulse|iec ?61000",
    ),
    (
        "diode_rectifier_zener",
        r"\bdiodes?\b|rectifiers?\b|schottky|\bzener|bridge rect|二极管|二極體|整流|稳压管|ダイオード|gleichrichter",
        r"forward voltage|reverse (?:leakage|current|voltage)|\bvrrm\b",
    ),
    (
        "bipolar",
        r"bipolar|\b(?:npn|pnp)\b|\bbjts?\b|darlington|digital transistor|bias resistor transistor|三极管|三極管|npn三|バイポーラ|\btransistoren?\b",
        r"collector|emitter|\bhfe\b|\bvceo\b",
    ),
    (
        "mosfet_jfet",
        r"mosfets?\b|\bjfets?\b|(?:n|p).channel|power mos|field.?effect|场效应|場效|nチャネル|pチャネル|電界効果",
        r"gate.source|drain.source|\brds|\bvgs|\bqg\b",
    ),
    (
        "igbt_thyristor_wide_bandgap",
        r"\bigbts?\b|thyristors?\b|\btriacs?\b|\bscrs?\b|silicon carbide|\bsic (?:mosfet|power|schottky|diode)|\bgan (?:fet|hemt|transistor|power|on)|gallium nitride|\be.?hemt|晶闸管|可控硅|碳化硅|氮化镓|サイリスタ|トライアック",
        r"\bvdrm\b|\bigt\b|vce\(?sat|holding current",
    ),
    (
        "power_module",
        r"(?:igbt|mosfet|sic|thyristor|diode|rectifier|half.bridge|three.phase|3.phase|intelligent power|h.bridge|six.?pack|chopper|switch) (?:igbt |sic |mosfet |power |hermetic )*modules?|flow ?(?:pack|pim|boost|npc|phase|dual|mnpc|rpi)|miniskiip|semitrans|econopack|\bipms?\b|功率模块|智能功率|パワーモジュール|leistungsmodul",
        r"baseplate|isolation voltage|heatsink|mounting torque|\bvces\b",
    ),
    (
        "led_display",
        r"\bleds?\b|light.emitting|\blcds?\b|\boleds?\b|\btft\b|seven.segment|7.segment|dot matrix|backlight|display modules?|e.?paper|vacuum fluorescent|indicator lamp|发光|發光|数码管|液晶|显示|発光|表示器|leuchtdiode",
        r"luminous|\bmcd\b|wavelength|\bcri\b|colou?r temperature|viewing angle|pixel|backlight",
    ),
    (
        "optocoupler_photo",
        r"photo.?couplers?|opto.?couplers?|opto.?isolators?|photo.?transistors?|photo.?diodes?|photo.?relay|photo.?mos|pyroelectric|infrared detector|photointerrupter|optical (?:switch|sensor|receiver|transmitter|transceiver)|laser diodes?|infrared (?:emitting|emitter|receiver|led)|ir receiver|\bsolid.state relay (?:mosfet|photo)|光耦|光电|光電|红外|フォト|赤外|optokoppler|fotodiode|fototransistor",
        r"\bctr\b|current transfer ratio|collector.emitter|dark current|responsivity",
    ),
    (
        "logic",
        r"logic gates?|\b(?:nand|nor|xor|and|or) gates?|flip.?flops?|shift registers?|(?:line|address|bcd|binary|segment|decimal|octal|dual|\d) decoders?\b|decoders?/|demultiplexer|\bmultiplexers?\b|\binverters?\b.{0,20}(?:gate|hex|schmitt)|hex inverter|(?:bus|octal|line) (?:buffers?|transceivers?|drivers?)|(?:d.type|octal|hex|transparent|quad|addressable) latch(?:es)?\b|level (?:shifter|translator)|binary counter|74(?:hc|ls|lvc|ac|ahc|act|f|als|alvc)|cd4\d{3}|logic ic|逻辑|ロジック|触发器|非门|与门",
        r"\bcmos\b|propagation delay|schmitt|3.state|\bttl\b",
    ),
    (
        "amplifier_comparator_reference",
        r"(?:operational|instrumentation|differential|current.sense|difference|log|isolation|transimpedance|buffer|video) amplifiers?|\bop.?amps?\b|comparators?\b|voltage references?|precision reference|current sense monitor|运算放大器|运放|比较器|基准|オペアンプ|コンパレータ|基準電圧|operationsverst",
        r"offset voltage|gain.bandwidth|slew rate|\bcmrr\b|\bpsrr\b",
    ),
    (
        "converter_adc_dac",
        r"digital potentiometer|digitally controlled potentiometer|tap digital|analog.to.digital|digital.to.analog|\badcs?\b|\bdacs?\b|a/d converter|d/a converter|analog front.?end|delta.sigma|sigma.delta|successive.approximation|模数转换|数模转换|模拟前端|a/dコンバータ|d/aコンバータ",
        r"\bmsps\b|\bksps\b|\blsb\b|\bsnr\b|\binl\b|\bdnl\b",
    ),
    (
        "regulator_linear",
        r"linear regulators?|\bldos?\b|low.?drop.?out|(?:positive|negative|adjustable|fixed)[a-z -]{0,14} voltage regulators?|voltage regulators?\b|termination regulators?|three.terminal|低压差|线性稳压|三端稳压|レギュレータ|spannungsregler",
        r"dropout|line regulation|load regulation|quiescent",
    ),
    (
        "converter_switching_battery",
        r"(?:step.?down|step.?up|buck|boost|buck.boost|switching|synchronous|flyback|pwm|resonant|pfc)[a-z /-]{0,24}(?:converters?|regulators?|controllers?)|charge pump|(?:battery|li.?ion)[a-z -]{0,14}(?:charger|protection|management|monitor|gauge)|power management|\bpmic\b|ac.?dc (?:controller|switcher)|primary side|wireless power (?:receiver|transmitter)|降压|升压|充电|锂电|电源管理|同步整流|スイッチングレギュレータ|dc/dcコンバータ(?:ic|用)|充電",
        r"switching frequency|inductor|soft.?start|feedback|\bpwm\b",
    ),
    (
        "driver_motor_gate_led",
        r"(?:motor|gate|led|stepper|half.bridge|h.bridge|relay|mosfet|igbt|solenoid|backlight|lcd|display|laser|bldc)[a-z -]{0,12} ?drivers?|constant current|motor controllers?|led controllers?|驱动器|驱动芯片|电机驱动|恒流|モータドライバ|ledドライバ|ゲートドライバ|motortreiber|led.treiber",
        r"\bdriver\b|output current|dimming|dead.?time|shoot.through|microstep",
    ),
    (
        "interface_isolator_switch",
        r"digital isolators?|(?:rs.?485|rs.?232|rs.?422|can|lin|usb|lvds|ethernet|i2c|i²c|bus|hdmi|pcie?|serial)[a-z /.0-9-]{0,16}(?:transceivers?|bridge|controllers?|hub|repeater|phy|redriver|expander|isolator)|analog (?:switch|multiplexer)|load switch|high.side switch|power switch|usb.to|\buarts?\b|\bserdes\b|io.link|模拟开关|隔离器|收发器|接口芯片|アナログスイッチ|トランシーバ|schnittstellen",
        r"\bbaud|\bmbps\b|differential|\bbus\b|common.mode transient",
    ),
    (
        "timer_clock",
        r"real.?time clock|\brtcs?\b|clock (?:generators?|buffers?|synthesi[sz]ers?|distribution|drivers?|cleaner)|\bpll\b|jitter attenuat|\btimers?\b (?:ic|circuit)|precision timer|555 timer|watchdog|supervisor|reset (?:ic|generator|circuit)|voltage detector|时钟|定时器|复位|リセット|リアルタイムクロック|電圧検出|echtzeituhr",
        r"jitter|\breset\b|calendar|alarm|timeout",
    ),
    (
        "memory_flash_eeprom_sram",
        r"flash memor|(?:serial|nor|nand|spi|parallel) flash|\be?eproms?\b|\bsrams?\b|\bfe?rams?\b|\bmrams?\b|static ram|nvsram|fifo|闪存|存储器|フラッシュメモリ|\bmask rom\b",
        r"\b(?:m|g|k)bit\b|sector|page program|erase|address inputs|\bwrite cycle",
    ),
    (
        "memory_dram_managed",
        r"\bs?drams?\b|\b(?:lp)?ddr\d?x?\b|\bemmcs?\b|\bufs\b|\bemcp|\bumcp|managed nand|solid.state drive|\bssds?\b|\bpsrams?\b|pseudo.?static|hyperram|memory card|microsd|sd card|\bdimm|\bnvme\b|动态随机|内存",
        r"\bbanks?\b|refresh|\bcas\b|burst",
    ),
    (
        "microcontroller",
        r"microcontrollers?\b|\bmcus?\b|single.chip micro|\bcortex.?-?m\d|\b8051\b|8.bit (?:micro|flash|mcu)|32.bit (?:micro|arm|mcu|risc)|单片机|微控制器|微控|マイコン|マイクロコントローラ|микроконтроллер|mikrocontroller",
        r"\bgpios?\b|\btimers\b|\bflash\b|\bsram\b|\bsysclk|\bswd\b|\bcortex",
    ),
    (
        "processor_dsp",
        r"(?:applications?|digital signal|signal|media|network|embedded|communications?|host|multicore) ?processors?|\bdsps?\b|\bcortex.?-?a\d+|\bi\.mx|system.on.(?:a.)?chip|\bmpus?\b|\b(?:ai|vision|multimedia|risc.?v|linux) soc\b|powerquicc|coldfire.{0,20}microprocessor|\d\d.bit (?:risc )?microprocessor|\bleon\d|微处理器|\bqoriq|sitara|处理器|プロセッサ|микропроцессор",
        r"\bcache\b|\bmmu\b|\bddr\d?\b|\bgpu\b|\bcores?\b",
    ),
    (
        "fpga_cpld",
        r"\bfpgas?\b|\bcplds?\b|field.programmable|programmable logic|\bpld\b|可编程逻辑|\bплис\b",
        r"\bluts?\b|logic elements|macrocells?|block ram|bitstream|\bjtag\b",
    ),
    (
        "rf_wireless_ic",
        r"(?:low.noise|rf|power|driver|gain.block|microwave|broadband|distributed|mmic|wideband)[a-z -]{0,14}amplifiers?|\blna\b|gain blocks?|\bmmics?\b|rf (?:switch|transceiver|front.?end|transistor|power)|\bmixers?\b|\bvco\b|transceiver ic|wireless (?:soc|mcu|transceiver)|sub.?1.?ghz|bluetooth (?:soc|low energy soc)|射频|无线收发|低噪声|高周波",
        r"\bghz\b|noise figure|\bp1db\b|\boip3\b|\bdbm\b",
    ),
    (
        "sensor",
        r"sensors?\b|accelerometers?|gyroscopes?|magnetometer|hall.?effect|hall (?:ic|switch)|thermopile|load cell|pressure transducer|encoder ic|传感器|傳感器|霍尔|感测|センサ|ホールic|датчик|fühler|drucksensor",
        r"sensitivity|humidity|\bpressure\b|magnetic|\brange\b",
    ),
    (
        "audio_video",
        r"audio (?:codec|amplifier|power|dac|adc|processor|dsp)|\bcodecs?\b|class.?d|class.?ab|headphone (?:amplifier|driver)|speaker driver|microphone pre|video (?:decoder|encoder|processor|switch|buffer)|image sensor|\bhdmi (?:tx|rx|transmitter|receiver)|voltage.controlled amplifier|echo processor|synthesizer ic|音频|功放|图像传感器|オーディオ|イメージセンサ",
        r"\bthd|\bdba?\b|stereo|\bi2s\b|\bpixel|\bvca\b",
    ),
    (
        "module_wireless_gnss",
        r"(?:wi.?fi|wireless|bluetooth|ble|lora(?:wan)?|zigbee|gnss|gps|lte|cellular|nb.?iot|4g|5g|cat.?m|cat.?1|rf|iot|gsm|radio|transceiver|mesh|wlan|uwb)[a-z0-9 /.+&-]{0,24}modules?|system.on.module|computer.on.module|single.board computer|core board|无线模块|模组|蓝牙模块|定位模块|無線モジュール|funkmodul",
        r"certif|\bfcc\b|antenna|at commands?|\bsim\b|u\.fl",
    ),
    (
        "module_dcdc_acdc",
        r"(?:dc.?/?.?dc|ac.?/?.?dc|dc-ac)[a-z -]{0,16}(?:converters?|modules?|power)|power supp(?:ly|lies)|(?:isolated|encapsulated|point.of.load|brick)[a-z -]{0,16}converters?|switching power|led power|电源模块|开关电源|隔离电源|スイッチング電源|dc.?dcコンバータ|netzteil|wandler",
        r"input voltage range|isolation voltage|output (?:power|voltage)|\bmtbf\b|efficiency|ripple",
    ),
    (
        "connector_board_wire",
        r"board.to.board|wire.to.board|wire.to.wire|terminal blocks?|pin headers?|box headers?|female headers?|\bcrimp|\bfpc\b|\bffc\b|\bidc\b|card edge|backplane|mezzanine|ic sockets?|dip sockets?|\bplcc sockets?|socket strips?|rectangular connector|housings?\b.{0,20}(?:crimp|pitch)|连接器|連接器|接线端子|端子台|排针|排母|基板対|コネクタ|ic.?sockel|leiterplattenklemm|stiftleiste|buchsenleiste|steckverbinder|anschlussklemm",
        r"\bpitch\b|connectors?\b|contacts?\b|positions?|mating|circuits",
    ),
    (
        "connector_interface",
        r"\busb\b[a-z0-9 .-]{0,18}(?:connector|receptacle|plug|jack|socket)|type.?c (?:connector|receptacle|plug)|\brj.?45|\brj.?11|modular jacks?|\bhdmi connector|d.?sub|\bcoaxial|\bsm[ab] (?:connector|jack|plug|female|male|coax|straight|right)|\bbnc\b|\bmmcx|\bu\.fl|circular connectors?|\bm(?:5|8|12)\b.{0,16}(?:connector|circular|coded|push|cable|plug|socket|receptacle)|\bxlr\b|audio jacks?|phone jacks?|dc (?:power )?jacks?|power (?:inlet|entry|connector)|\biec ?60320|sim card (?:connector|holder|socket)|card connectors?|\bsfp\b|appliance inlet|speakon|banana|插座|耳机座|圆形连接器|同軸|丸形|rundsteck|gerätestecker|netzbuchse|kaltgeräte",
        r"connectors?\b|jacks?\b|receptacle|impedance|shell|mating|cable",
    ),
    (
        "switch_button_encoder",
        r"(?:toggle|slide|tact|tactile|tactil|rocker|push.?button|rotary|dip|micro|snap.action|key|keylock|detect(?:or|ion)?|limit|membrane|reed|basic|code|coded|joystick|thumbwheel|selector|illuminated|mechanical) ?switch(?:es)?|push.?buttons?|(?:rotary|incremental|absolute) encoders?|keypad|joystick|navigation switch|轻触开关|拨动开关|按键|拨码|微动开关|编码器|按钮|スイッチ|エンコーダ|drucktaster|\btaster|kippschalter|schiebeschalter|drehschalter|codierschalter|mikroschalter|schalter\b",
        r"\bspdt\b|\bspst\b|\bdpdt\b|actuator|operating force|travel|detent|contact resistance",
    ),
    (
        "relay_contactor",
        r"\brelays?\b|contactors?\b|\brelais\b|继电器|繼電器|接触器|リレー|\bschütz",
        r"coil (?:voltage|resistance|power)|contact (?:rating|form|material)|\bspdt\b|\bdpdt\b|must operate|pick.?up voltage",
    ),
    (
        "buzzer_speaker_microphone_motor",
        r"buzzers?\b|loudspeakers?|\bspeakers?\b|(?:sub)?woofers?\b|tweeters?\b|passive radiators?|microphones?\b|\bmems mic|piezo(?:electric)? (?:sounder|element|transducer|buzzer|bender)|sounders?\b|audio transducer|vibration motors?|\b(?:stepper|stepping|dc|bldc|brushless|servo|gear|geared|coreless|synchronous|step|linear|micro|hybrid) ?motors?\b|(?:axial|cooling|dc|ac|ec|centrifugal|brushless|tubeaxial|maglev) (?:\w+ )?(?:fans?|blowers?)\b|fan series|solenoids?\b|receivers? .{0,12}hearing|蜂鸣器|扬声器|喇叭|麦克风|马达|电机|风扇|ブザー|スピーカ|マイクロホン|モータ|ファン|lautsprecher|summer\b|schrittmotor|\bmotoren?\b|lüfter|ventilator",
        r"\bmotors?\b|\bfans?\b|blowers?\b|sound pressure|\bspl\b|resonant frequency|\brpm\b|torque|airflow|\bcfm\b",
    ),
    (
        "battery_holder_fuse_holder",
        r"battery (?:holders?|clips?|contacts?|retainers?|box|cases?|snaps?)|coin cell (?:holder|retainer|battery)|fuse.?(?:holders?|clips?|blocks?|carriers?|bases?)|holders? for .{0,20}(?:fuse|batter|cell)|电池座|电池盒|保险丝座|熔断器座|電池ホルダ|ヒューズホルダ|sicherungshalter|batteriehalter",
        r"\bcr\d{4}\b|\b18650\b|\baaa?\b|5 ?x ?20",
    ),
    // A cell is not one of the 48: it must not pass for its holder.
    (
        BATTERY,
        r"lithium.{0,16}batter|li.?(?:ion|socl|mno|po).{0,12}(?:batter|cell)|(?:alkaline|nimh|ni.mh|coin|button|rechargeable|primary) (?:cell )?batter|\bbattery (?:pack|cell|type)|batteries\b|锂电池|リチウム.{0,4}電池|lithiumbatterie",
        r"\bmah\b|nominal capacity|discharge|\bcr\d{4}\b|self.discharge",
    ),
    (
        "fastener_spacer_insert",
        r"spacers?\b|stand.?offs?|threaded inserts?|\binserts?\b|\bscrews?\b|\bnuts?\b|washers?\b|rivets?\b|self.clinching|press.?fit (?:nut|stud)|\bstuds?\b|fasteners?\b|\bbolts?\b|\bpillars?\b|jack ?screws?|card guides?|board supports?|cable tie|螺丝|螺钉|螺柱|螺母|垫片|铆|隔离柱|スペーサ|ねじ|ネジ|ナット|ワッシャ|スタッド|abstands(?:bolzen|halter|hülse)|distanz(?:hülse|bolzen|rolle)|schrauben?\b|gewinde(?:einsatz|buchse|bolzen)|muttern?\b|unterlegscheibe|einpress",
        r"thread|\bm[2-8]\b|\bunc\b|hexagon|across flats|brass|stainless|nylon|zinc plated|gewinde|messing",
    ),
    (
        "heatsink_shield_enclosure_clip",
        r"heat.?sinks?|heat pipes?|thermal (?:pads?|interface|grease|tape)|gap filler|graphite sheet|サーマルインターフェ|グラファイト|shield(?:ing)? (?:cans?|clips?|cabinets?|covers?|frames?|cases?)|emi shield|rf shield|gaskets?\b|enclosures?\b|\bhousings? for electronics|instrument case|\bcabinets?\b|din.rail (?:housing|enclosure)|board clips?|grounding clip|spring (?:clips?|contacts?|fingers?)|light.?pipes?|\blens(?:es)?\b|reflectors?\b|\bknobs?\b|\bhandles?\b|散热|导热|屏蔽|外壳|机箱|旋钮|ヒートシンク|放熱|シールド|ケース\b|筐体|つまみ|kühlkörper|wärmeleit|gehäuse(?:serie|system|reihe)|abschirm|schirmgehäuse|drehkn[oö]pf",
        r"thermal resistance|°c/w|k/w|\balumin[iu]+m\b|\banodi[sz]ed|\bip ?6\d|\babs\b|extru",
    ),
];

const BATTERY: &str = "battery";

/// Words of these stand on the first page of many a sheet that is about something else: "no heatsink needed",
/// "screw terminals", "battery clip for test". Only its title, name and place count in full.
fn mentioned(id: &str) -> bool {
    matches!(
        id,
        "fastener_spacer_insert" | "heatsink_shield_enclosure_clip" | BATTERY | "fpga_cpld" | "processor_dsp"
    )
}

struct Words {
    id: &'static str,
    names: Regex,
    goes_with: Regex,
}

fn words() -> &'static [Words] {
    static LIST: OnceLock<Vec<Words>> = OnceLock::new();
    LIST.get_or_init(|| {
        WORDS
            .iter()
            .map(|(id, names, with)| Words {
                id,
                names: Regex::new(names).expect("valid regex"),
                goes_with: Regex::new(with).expect("valid regex"),
            })
            .collect()
    })
}

/// The categories that a maker of a table of `makers.toml` mostly has. A nudge between near equals.
fn usual(kind: &str, id: &str) -> bool {
    match kind {
        "passive" => {
            id.starts_with("resistor")
                || id.starts_with("capacitor")
                || matches!(
                    id,
                    "inductor_ferrite" | "transformer_choke" | "thermistor_varistor"
                )
        }
        "timing" => id == "crystal_resonator_oscillator",
        "connector" => id.starts_with("connector"),
        "electromechanical" => matches!(
            id,
            "relay_contactor" | "switch_button_encoder" | "buzzer_speaker_microphone_motor"
        ),
        "led" => matches!(id, "led_display" | "optocoupler_photo"),
        "sensor" => id == "sensor",
        "module" => id.starts_with("module"),
        "memory" => id.starts_with("memory"),
        "logic" => id == "microcontroller",
        "programmable" => id == "fpga_cpld",
        "discrete" => matches!(
            id,
            "diode_rectifier_zener"
                | "bipolar"
                | "mosfet_jfet"
                | "igbt_thyristor_wide_bandgap"
                | "tvs_esd_gdt"
        ),
        "mechanical" => matches!(id, "fastener_spacer_insert" | "heatsink_shield_enclosure_clip"),
        "holder" => id == "battery_holder_fuse_holder",
        "sound" => id == "buzzer_speaker_microphone_motor",
        "managed" => id == "memory_dram_managed",
        "processor" => id == "processor_dsp",
        "power" => matches!(id, "power_module" | "igbt_thyristor_wide_bandgap"),
        _ => false,
    }
}

/// The best category and how far it leads: under 1 is a toss-up. `name` is what file and link call the sheet,
/// `trail` the pages that lead to it, whose addresses often name the kind of part.
pub fn guess(t: &PageText, name: &str, trail: &str, kind: &str, pins: u32) -> (String, f64) {
    let plain = |s: &str| {
        s.to_lowercase()
            .replace(['_', '-', '/', '.', '%', '+'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    // Part of a connector's name and no fastener.
    let low = |s: String| {
        s.to_lowercase()
            .replace("screw-lock", "lock")
            .replace("screw terminal", "terminal")
    };
    // Large words are often set one to a line.
    let head = low(title(t)).replace(" | ", " ");
    let (name, trail) = (plain(name), plain(trail));
    // The sheets of these makers begin with a cover and contents that name no kind of part.
    let more = if matches!(kind, "programmable" | "processor") {
        1..5
    } else {
        1..2
    };
    let first = low(page_string(t, 0));
    let second = low(more.map(|p| page_string(t, p) + "\n").collect());
    let titled = |id: &str| words().iter().any(|w| w.id == id && w.names.is_match(&head));
    let (wide, module) = (titled("igbt_thyristor_wide_bandgap"), titled("power_module"));
    // "For DC/DC converters" stands on the sheets of what goes into one.
    let inside = re!(
        r"\b(?:sot|t?qfn|w?dfn|m?sop|soic|t?ssop|esop)\b|typical application circuit|current.mode|external (?:mosfet|inductor)|chokes?\b|capacitors? (?:series|for)|op.?amp|operational amp"
    )
    .is_match(&format!("{head}\n{first}"));
    let mut scores: Vec<(f64, &str)> = words()
        .iter()
        .map(|w| {
            #[allow(clippy::cast_precision_loss, reason = "a handful of hits")]
            let hits = |r: &Regex, s: &str, most: usize| r.find_iter(s).take(most).count() as f64;
            let page = if mentioned(w.id) { 0.3 } else { 1.0 };
            // Their names contain those of what is inside or behind: the IGBT, the motor, the converter.
            let of_title = match w.id {
                "power_module" | "driver_motor_gate_led" | "microcontroller" => 8.0,
                "battery_holder_fuse_holder" | "resistor_network" => 9.0,
                _ => 5.0,
            };
            let mut s = of_title * hits(&w.names, &head, 2)
                + 3.0 * hits(&w.names, &name, 1)
                + 3.0 * hits(&w.names, &trail, 1)
                + page * hits(&w.names, &first, 4)
                + 0.3 * page * hits(&w.names, &second, 4)
                + 0.5 * hits(&w.goes_with, &first, 4)
                + 0.2 * hits(&w.goes_with, &second, 4);
            // What a maker mostly makes decides between near equals and never alone.
            // Who makes nothing but processors or programmable logic calls the sheet by its name alone.
            let (least, nudge) = match kind {
                "programmable" | "processor" => (0.3, 5.0),
                _ => (1.0, 2.5),
            };
            if s >= least && usual(kind, w.id) {
                s += nudge;
            }
            // "SiC MOSFET module" names all three, and the rarer word is the one that tells.
            let weaker = match w.id {
                "module_dcdc_acdc" => inside,
                "mosfet_jfet" | "diode_rectifier_zener" => wide || module,
                "igbt_thyristor_wide_bandgap" => module,
                "memory_dram_managed" => head.contains("termination regulator"),
                _ => false,
            };
            (if weaker { s * 0.5 } else { s }, w.id)
        })
        .collect();
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    let id = match scores[0].1 {
        "microcontroller" if pins > SMALL => "microcontroller_large",
        "microcontroller" => "microcontroller_small",
        id => id,
    };
    let lead = scores[0].0 - scores[1].0;
    // Better no guess than a wrong one: there are more documents than places.
    if scores[0].0 < 3.0 || lead < 0.5 || id == BATTERY {
        return (UNKNOWN.to_owned(), 0.0);
    }
    (id.to_owned(), lead)
}

pub const UNKNOWN: &str = "unknown";

/// Parts whose sheet assigns no pins at all.
pub fn without_pins(id: &str) -> bool {
    id.starts_with("capacitor")
        || id.starts_with("connector")
        || matches!(
            id,
            "resistor_chip"
                | "resistor_power_shunt_tht"
                | "thermistor_varistor"
                | "inductor_ferrite"
                | "fuse_ptc"
                | "battery_holder_fuse_holder"
                | "fastener_spacer_insert"
                | "heatsink_shield_enclosure_clip"
        )
}

/// Parts that never have a hundred pins: such a number is a reel, a load or a lens.
pub fn few_pins(id: &str) -> bool {
    without_pins(id) && !id.starts_with("connector")
        || matches!(
            id,
            "resistor_network"
                | "potentiometer_trimmer"
                | "transformer_choke"
                | "filter_rf_passive_antenna"
                | "crystal_resonator_oscillator"
                | "tvs_esd_gdt"
                | "diode_rectifier_zener"
                | "bipolar"
                | "mosfet_jfet"
                | "igbt_thyristor_wide_bandgap"
                | "power_module"
                | "led_display"
                | "optocoupler_photo"
                | "switch_button_encoder"
                | "relay_contactor"
                | "buzzer_speaker_microphone_motor"
                | "module_dcdc_acdc"
        )
}
#[cfg(test)]
mod tests {
    use super::super::sheet::text_of;
    use super::*;

    #[test]
    fn every_category_has_words() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts");
        assert_eq!(load(&root).unwrap().len(), 48);
    }

    #[test]
    fn from_resistor_to_spacer() {
        let g = |text: &str, pins: u32| guess(&text_of(&[text]), "", "", "links", pins).0;
        assert_eq!(g("RC Series\nThick Film Chip Resistors", 2), "resistor_chip");
        assert_eq!(
            g("Hex Spacer M3\nBrass, thread length 6", 0),
            "fastener_spacer_insert"
        );
        assert_eq!(
            g("Kühlkörper SK 104\nWärmewiderstand", 0),
            "heatsink_shield_enclosure_clip"
        );
        assert_eq!(g("G5 Power Relay\nCoil voltage 12 V", 5), "relay_contactor");
        assert_eq!(g("32-bit MCU\nCortex-M4", 144), "microcontroller_large");
        assert_eq!(g("32-bit MCU\nCortex-M0", 32), "microcontroller_small");
        assert_eq!(g("4Gb DDR3 SDRAM\n8 banks", 96), "memory_dram_managed");
        assert_eq!(g("Coin Cell Holder\nfor CR2032", 0), "battery_holder_fuse_holder");
        assert_eq!(
            g("N-Channel Silicon Carbide MOSFET Module\nVDS 1200 V", 0),
            "power_module"
        );
        assert_eq!(
            g("N-Channel SiC MOSFET\nVDS 1200 V", 3),
            "igbt_thyristor_wide_bandgap"
        );
        assert_eq!(
            g("2A DDR Termination Regulator\nfor DDR3 and DDR4", 8),
            "regulator_linear"
        );
        assert_eq!(
            g("Buck-Boost DC/DC Converter\nTypical application circuit, QFN", 10),
            "converter_switching_battery"
        );
        assert_eq!(g("lorem ipsum", 0), UNKNOWN);
    }
}
