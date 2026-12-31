//! Integrated circuits by category: each product is a line of data, one generator draws them all.

use super::*;
use Pack::{Grid, In};

pub enum Pack {
    In(Family, u32, u32),
    /// Balls per side, from and to.
    Grid(i64, i64),
}

type Extra = (T, &'static str, [Option<f64>; 3], &'static str);

pub struct Product {
    pub category: &'static str,
    title: T,
    packs: &'static [Pack],
    /// The supply pin, which the limits name as well, and its absolute maximum.
    supply: (&'static str, &'static [f64]),
    /// `name:kind:text`, the ones no part can do without first. `#` counts channels, `name#8` at most eight.
    pins: &'static str,
    amps: &'static [f64],
    extra: &'static [Extra],
}

const fn w(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}

const fn typ(v: f64) -> [Option<f64>; 3] {
    [None, Some(v), None]
}
const fn max(v: f64) -> [Option<f64>; 3] {
    [None, None, Some(v)]
}
const fn upto(t: f64, m: f64) -> [Option<f64>; 3] {
    [None, Some(t), Some(m)]
}

/// What a pin does, by the word the products use for it.
const TEXTS: [(&str, T); 46] = [
    ("in", w("Input.", "输入", "入力", "Eingang")),
    ("out", w("Output.", "输出", "出力", "Ausgang")),
    (
        "inp",
        w(
            "Non-inverting input.",
            "同相输入",
            "非反転入力",
            "Nichtinvertierender Eingang",
        ),
    ),
    (
        "inn",
        w(
            "Inverting input.",
            "反相输入",
            "反転入力",
            "Invertierender Eingang",
        ),
    ),
    (
        "en",
        w(
            "Enable, active high.",
            "使能端，高电平有效",
            "イネーブル入力",
            "Freigabe, aktiv High",
        ),
    ),
    (
        "oe",
        w(
            "Output enable, active low.",
            "输出使能，低电平有效",
            "出力イネーブル",
            "Ausgangsfreigabe, aktiv Low",
        ),
    ),
    (
        "clk",
        w("Clock input.", "时钟输入", "クロック入力", "Takteingang"),
    ),
    (
        "rst",
        w(
            "Reset, active low.",
            "复位，低电平有效",
            "リセット入力",
            "Reset, aktiv Low",
        ),
    ),
    ("data", w("Data line.", "数据线", "データ線", "Datenleitung")),
    (
        "addr",
        w("Address input.", "地址输入", "アドレス入力", "Adresseingang"),
    ),
    (
        "sda",
        w("Serial data.", "串行数据", "シリアルデータ", "Serielle Daten"),
    ),
    (
        "scl",
        w("Serial clock.", "串行时钟", "シリアルクロック", "Serieller Takt"),
    ),
    (
        "cs",
        w(
            "Chip select, active low.",
            "片选，低电平有效",
            "チップセレクト",
            "Bausteinauswahl, aktiv Low",
        ),
    ),
    (
        "sdi",
        w(
            "Serial data input.",
            "串行数据输入",
            "シリアルデータ入力",
            "Serieller Dateneingang",
        ),
    ),
    (
        "sdo",
        w(
            "Serial data output.",
            "串行数据输出",
            "シリアルデータ出力",
            "Serieller Datenausgang",
        ),
    ),
    (
        "irq",
        w(
            "Interrupt output, open drain.",
            "中断输出，开漏",
            "割り込み出力",
            "Interrupt-Ausgang, Open Drain",
        ),
    ),
    (
        "ref",
        w("Reference voltage.", "基准电压", "基準電圧", "Referenzspannung"),
    ),
    (
        "ain",
        w("Analog input.", "模拟输入", "アナログ入力", "Analoger Eingang"),
    ),
    (
        "aout",
        w("Analog output.", "模拟输出", "アナログ出力", "Analoger Ausgang"),
    ),
    (
        "vin",
        w("Power input.", "电源输入", "電源入力", "Leistungseingang"),
    ),
    (
        "vout",
        w(
            "Regulated output.",
            "稳压输出",
            "安定化出力",
            "Geregelter Ausgang",
        ),
    ),
    (
        "fb",
        w(
            "Feedback input.",
            "反馈输入",
            "フィードバック入力",
            "Rückkopplungseingang",
        ),
    ),
    (
        "sw",
        w("Switching node.", "开关节点", "スイッチング端子", "Schaltknoten"),
    ),
    (
        "boot",
        w(
            "Bootstrap capacitor.",
            "自举电容",
            "ブートストラップ容量接続",
            "Bootstrap-Kondensator",
        ),
    ),
    (
        "ss",
        w(
            "Soft-start capacitor.",
            "软启动电容",
            "ソフトスタート容量接続",
            "Kondensator für den Sanftanlauf",
        ),
    ),
    (
        "pg",
        w(
            "Power good, open drain.",
            "电源正常指示，开漏",
            "パワーグッド出力",
            "Statusausgang, Open Drain",
        ),
    ),
    (
        "bat",
        w("Battery terminal.", "电池端", "電池接続端子", "Batterieanschluss"),
    ),
    (
        "ts",
        w(
            "Battery temperature sense.",
            "电池温度检测",
            "電池温度検出",
            "Messung der Batterietemperatur",
        ),
    ),
    (
        "prog",
        w(
            "Current setting resistor.",
            "电流设定电阻",
            "電流設定抵抗",
            "Widerstand zur Stromeinstellung",
        ),
    ),
    (
        "sense",
        w(
            "Current sense input.",
            "电流检测输入",
            "電流検出入力",
            "Strommesseingang",
        ),
    ),
    (
        "gh",
        w(
            "High-side gate drive.",
            "高边栅极驱动",
            "ハイサイドゲート駆動",
            "Gate-Treiber, High-Side",
        ),
    ),
    (
        "gl",
        w(
            "Low-side gate drive.",
            "低边栅极驱动",
            "ローサイドゲート駆動",
            "Gate-Treiber, Low-Side",
        ),
    ),
    (
        "fault",
        w(
            "Fault output, active low.",
            "故障输出，低电平有效",
            "異常検出出力",
            "Fehlerausgang, aktiv Low",
        ),
    ),
    ("bus", w("Bus line.", "总线", "バスライン", "Busleitung")),
    ("tx", w("Transmit data.", "发送数据", "送信データ", "Sendedaten")),
    (
        "rx",
        w("Receive data.", "接收数据", "受信データ", "Empfangsdaten"),
    ),
    (
        "sel",
        w("Select input.", "选择输入", "選択入力", "Auswahleingang"),
    ),
    (
        "xin",
        w("Crystal input.", "晶振输入", "水晶振動子入力", "Quarzeingang"),
    ),
    (
        "xout",
        w("Crystal output.", "晶振输出", "水晶振動子出力", "Quarzausgang"),
    ),
    (
        "clkout",
        w("Clock output.", "时钟输出", "クロック出力", "Taktausgang"),
    ),
    (
        "rf",
        w(
            "Antenna connection.",
            "天线端口",
            "アンテナ接続",
            "Antennenanschluss",
        ),
    ),
    (
        "dec",
        w(
            "Decoupling of an internal supply.",
            "内部电源去耦",
            "内部電源デカップリング",
            "Entkopplung einer internen Versorgung",
        ),
    ),
    (
        "spk",
        w(
            "Speaker output.",
            "扬声器输出",
            "スピーカ出力",
            "Lautsprecherausgang",
        ),
    ),
    (
        "mute",
        w("Mute input.", "静音输入", "ミュート入力", "Stummschaltung"),
    ),
    (
        "cmd",
        w("Command input.", "命令输入", "コマンド入力", "Befehlseingang"),
    ),
    (
        "gpio",
        w(
            "General purpose input/output.",
            "通用输入输出",
            "汎用入出力",
            "Universeller Ein-/Ausgang",
        ),
    ),
];

const LOW_V: &[f64] = &[2.2, 4.3, 4.6, 6.3, 6.8, 7.7];
const MID_V: &[f64] = &[6.8, 7.7, 13.2, 19.5, 26.4, 38.5, 44.0];
const PART_AMPS: &[f64] = &[0.12, 0.35, 0.7, 1.3, 2.4, 3.6];

const FREQ: T = w("Clock frequency", "时钟频率", "クロック周波数", "Taktfrequenz");
const DELAY: T = w("Propagation delay", "传输延迟", "伝搬遅延時間", "Laufzeit");
const OFFSET: T = w(
    "Input offset voltage",
    "输入失调电压",
    "入力オフセット電圧",
    "Eingangs-Offsetspannung",
);
const BANDWIDTH: T = w(
    "Gain-bandwidth product",
    "增益带宽积",
    "利得帯域幅積",
    "Verstärkungs-Bandbreite-Produkt",
);
const RESOLUTION: T = w("Resolution", "分辨率", "分解能", "Auflösung");
const RATE: T = w("Sampling rate", "采样率", "サンプリングレート", "Abtastrate");
const DATA_RATE: T = w("Data rate", "数据速率", "データレート", "Datenrate");
const DROPOUT: T = w("Dropout voltage", "压差", "入出力間電圧差", "Abfallspannung");
const SWITCHING: T = w(
    "Switching frequency",
    "开关频率",
    "スイッチング周波数",
    "Schaltfrequenz",
);
const TX_POWER: T = w("Transmit power", "发射功率", "送信出力", "Sendeleistung");
const SENSITIVITY: T = w(
    "Receiver sensitivity",
    "接收灵敏度",
    "受信感度",
    "Empfängerempfindlichkeit",
);
const JITTER: T = w("Period jitter", "周期抖动", "周期ジッタ", "Perioden-Jitter");
const ACCURACY: T = w("Accuracy", "精度", "精度", "Genauigkeit");
const DISTORTION: T = w(
    "Total harmonic distortion",
    "总谐波失真",
    "全高調波歪率",
    "Klirrfaktor",
);

pub const PRODUCTS: &[Product] = &[
    Product {
        category: "logic",
        title: w(
            "Quad 2-Input NAND Gate",
            "四路2输入与非门",
            "4回路2入力NANDゲート",
            "Vierfach-NAND-Gatter mit je zwei Eingängen",
        ),
        packs: &[In(Family::So, 14, 14), In(Family::Qfn, 14, 16)],
        supply: ("V_{CC}", LOW_V),
        pins: "#A#4:i:in #B#4:i:in #Y#4:o:out",
        amps: &[],
        extra: &[(DELAY, "t_{pd}", upto(4.2, 9.5), "ns")],
    },
    Product {
        category: "logic",
        title: w(
            "Octal Buffer with Three-State Outputs",
            "八路三态缓冲器",
            "8回路3ステートバッファ",
            "Achtfach-Puffer mit Tri-State-Ausgängen",
        ),
        packs: &[In(Family::So, 20, 20), In(Family::Qfn, 20, 20)],
        supply: ("V_{CC}", LOW_V),
        pins: "!1OE:i:oe !2OE:i:oe A#8:i:in Y#8:o:out",
        amps: &[],
        extra: &[(DELAY, "t_{pd}", upto(3.6, 7.8), "ns")],
    },
    Product {
        category: "logic",
        title: w(
            "8-Bit Shift Register with Latch",
            "带锁存的8位移位寄存器",
            "ラッチ付き8ビットシフトレジスタ",
            "8-Bit-Schieberegister mit Zwischenspeicher",
        ),
        packs: &[In(Family::So, 16, 16), In(Family::Qfn, 16, 16)],
        supply: ("V_{CC}", LOW_V),
        pins: "SER:i:sdi SRCLK:i:clk RCLK:i:clk !OE:i:oe !SRCLR:i:rst QS:o:sdo Q#8:o:out",
        amps: &[],
        extra: &[(FREQ, "f_{max}", [Some(28.0), Some(55.0), None], "MHz")],
    },
    Product {
        category: "logic",
        title: w(
            "Dual D-Type Flip-Flop",
            "双D触发器",
            "2回路Dフリップフロップ",
            "Zweifach-D-Flipflop",
        ),
        packs: &[In(Family::So, 14, 14)],
        supply: ("V_{CC}", LOW_V),
        pins: "#D#2:i:data #CP#2:i:clk !#RD#2:i:rst !#SD#2:i:in #Q#2:o:out !#Q#2:o:out",
        amps: &[],
        extra: &[(DELAY, "t_{pd}", upto(5.1, 12.0), "ns")],
    },
    Product {
        category: "amplifier_comparator_reference",
        title: w(
            "Dual Rail-to-Rail Operational Amplifier",
            "双路轨到轨运算放大器",
            "2回路レールツーレールオペアンプ",
            "Zweifach-Rail-to-Rail-Operationsverstärker",
        ),
        packs: &[In(Family::So, 8, 8), In(Family::Son, 8, 8)],
        supply: ("V+", MID_V),
        pins: "IN#+#2:a:inp IN#−#2:a:inn OUT#2:o:out",
        amps: &[],
        extra: &[
            (OFFSET, "V_{OS}", upto(0.4, 2.5), "mV"),
            (BANDWIDTH, "GBW", typ(3.2), "MHz"),
        ],
    },
    Product {
        category: "amplifier_comparator_reference",
        title: w(
            "Quad Comparator with Open-Drain Outputs",
            "四路开漏输出比较器",
            "4回路オープンドレインコンパレータ",
            "Vierfach-Komparator mit Open-Drain-Ausgängen",
        ),
        packs: &[In(Family::So, 14, 14)],
        supply: ("V_{CC}", MID_V),
        pins: "IN#+#4:a:inp IN#−#4:a:inn OUT#4:o:out",
        amps: &[],
        extra: &[
            (OFFSET, "V_{IO}", upto(1.1, 5.0), "mV"),
            (DELAY, "t_{pd}", typ(320.0), "ns"),
        ],
    },
    Product {
        category: "amplifier_comparator_reference",
        title: w(
            "Precision Voltage Reference",
            "精密电压基准",
            "高精度基準電圧IC",
            "Präzisions-Spannungsreferenz",
        ),
        packs: &[In(Family::So, 8, 8), In(Family::Sot, 5, 6)],
        supply: ("V_{IN}", MID_V),
        pins: "OUT:o:ref EN:i:en NR:a:dec",
        amps: &[0.005, 0.01, 0.02],
        extra: &[(ACCURACY, "ΔV_{OUT}", max(0.08), "%")],
    },
    Product {
        category: "converter_adc_dac",
        title: w(
            "8-Channel Analog-to-Digital Converter",
            "8通道模数转换器",
            "8チャネルA/Dコンバータ",
            "8-Kanal-Analog-Digital-Umsetzer",
        ),
        packs: &[In(Family::So, 16, 20), In(Family::Qfn, 16, 24)],
        supply: ("V_{DD}", LOW_V),
        pins: "SCLK:i:scl DIN:i:sdi DOUT:o:sdo !CS:i:cs REF:a:ref AIN#8:a:ain",
        amps: &[],
        extra: &[
            (RESOLUTION, "N", typ(12.0), "bit"),
            (RATE, "f_{S}", max(550.0), "kS/s"),
        ],
    },
    Product {
        category: "converter_adc_dac",
        title: w(
            "Quad Digital-to-Analog Converter",
            "四通道数模转换器",
            "4チャネルD/Aコンバータ",
            "Vierfach-Digital-Analog-Umsetzer",
        ),
        packs: &[In(Family::So, 14, 16), In(Family::Qfn, 16, 16)],
        supply: ("V_{DD}", LOW_V),
        pins: "SDA:b:sda SCL:i:scl REF:a:ref ADDR:i:addr !LDAC:i:in OUT#4:a:aout",
        amps: &[],
        extra: &[
            (RESOLUTION, "N", typ(16.0), "bit"),
            (OFFSET, "V_{OS}", upto(0.6, 4.0), "mV"),
        ],
    },
    Product {
        category: "regulator_linear",
        title: w(
            "Low-Dropout Linear Regulator",
            "低压差线性稳压器",
            "低ドロップアウトリニアレギュレータ",
            "Linearregler mit niedriger Abfallspannung",
        ),
        packs: &[In(Family::Sot, 5, 5), In(Family::Son, 6, 8), In(Family::So, 8, 8)],
        supply: ("V_{IN}", MID_V),
        pins: "OUT:o:vout EN:i:en FB:a:fb PG:o:pg NR:a:dec",
        amps: &[0.12, 0.35, 0.55, 0.9, 1.3],
        extra: &[(DROPOUT, "V_{DO}", upto(180.0, 340.0), "mV")],
    },
    Product {
        category: "converter_switching_battery",
        title: w(
            "Synchronous Step-Down Converter",
            "同步降压转换器",
            "同期整流降圧コンバータ",
            "Synchroner Abwärtswandler",
        ),
        packs: &[
            In(Family::Son, 8, 12),
            In(Family::Qfn, 12, 20),
            In(Family::So, 8, 8),
        ],
        supply: ("V_{IN}", MID_V),
        pins: "SW:o:sw FB:a:fb EN:i:en BST:a:boot SS:a:ss PGOOD:o:pg COMP:a:dec SYNC:i:clk",
        amps: PART_AMPS,
        extra: &[(
            SWITCHING,
            "f_{SW}",
            [Some(450.0), Some(520.0), Some(590.0)],
            "kHz",
        )],
    },
    Product {
        category: "converter_switching_battery",
        title: w(
            "Single-Cell Battery Charger",
            "单节电池充电器",
            "1セル電池充電IC",
            "Laderegler für eine Zelle",
        ),
        packs: &[
            In(Family::Son, 8, 10),
            In(Family::So, 8, 8),
            In(Family::Qfn, 16, 24),
        ],
        supply: ("V_{BUS}", MID_V),
        pins: "BAT:p:bat PROG:a:prog TS:a:ts !CHG:o:out !CE:i:en !INT:o:irq SDA:b:sda SCL:i:scl SW#2:o:sw",
        amps: &[0.35, 0.7, 1.3, 2.4],
        extra: &[(ACCURACY, "ΔV_{BAT}", max(0.6), "%")],
    },
    Product {
        category: "driver_motor_gate_led",
        title: w(
            "Dual H-Bridge Motor Driver",
            "双H桥电机驱动器",
            "デュアルHブリッジモータドライバ",
            "Zweifach-H-Brücken-Motortreiber",
        ),
        packs: &[In(Family::So, 16, 20), In(Family::Qfn, 16, 24)],
        supply: ("V_{M}", MID_V),
        pins: "!SLEEP:i:en !FAULT:o:fault AIN#2:i:in BIN#2:i:in AOUT#2:o:out BOUT#2:o:out SEN#2:a:sense",
        amps: &[0.7, 1.3, 2.4, 3.6],
        extra: &[],
    },
    Product {
        category: "driver_motor_gate_led",
        title: w(
            "Three-Phase Gate Driver",
            "三相栅极驱动器",
            "3相ゲートドライバ",
            "Dreiphasiger Gate-Treiber",
        ),
        packs: &[In(Family::So, 24, 28), In(Family::Qfn, 24, 48)],
        supply: ("V_{CC}", MID_V),
        pins: "EN:i:en !FAULT:o:fault HIN#3:i:in LIN#3:i:in HO#3:o:gh LO#3:o:gl VB#3:a:boot VS#3:a:sw CS#3:a:sense",
        amps: &[],
        extra: &[(DELAY, "t_{on}", upto(95.0, 170.0), "ns")],
    },
    Product {
        category: "driver_motor_gate_led",
        title: w(
            "16-Channel Constant-Current LED Driver",
            "16通道恒流LED驱动器",
            "16チャネル定電流LEDドライバ",
            "16-Kanal-Konstantstrom-LED-Treiber",
        ),
        packs: &[In(Family::So, 24, 24), In(Family::Qfn, 24, 32)],
        supply: ("V_{DD}", LOW_V),
        pins: "SDI:i:sdi SDO:o:sdo CLK:i:clk LE:i:in !OE:i:oe REXT:a:prog OUT#16:o:out",
        amps: &[0.045, 0.06, 0.09],
        extra: &[(ACCURACY, "ΔI_{OUT}", upto(1.5, 3.0), "%")],
    },
    Product {
        category: "interface_isolator_switch",
        title: w(
            "CAN Bus Transceiver",
            "CAN总线收发器",
            "CANバストランシーバ",
            "CAN-Bus-Transceiver",
        ),
        packs: &[In(Family::So, 8, 8), In(Family::Son, 8, 8)],
        supply: ("V_{CC}", LOW_V),
        pins: "TXD:i:tx RXD:o:rx CANH:b:bus CANL:b:bus STB:i:en V_{IO}:p:dec",
        amps: &[],
        extra: &[(DATA_RATE, "DR", max(5.0), "Mbit/s")],
    },
    Product {
        category: "interface_isolator_switch",
        title: w(
            "Quad Digital Isolator",
            "四通道数字隔离器",
            "4チャネルデジタルアイソレータ",
            "Vierfach-Digitalisolator",
        ),
        packs: &[In(Family::So, 16, 16)],
        supply: ("V_{DD1}", LOW_V),
        pins: "V_{DD2}:p:vin GND2:g:gnd EN2:i:en IN#4:i:in OUT#4:o:out",
        amps: &[],
        extra: &[
            (words::ISOLATION, "V_{iso}", [Some(3750.0), None, None], "V"),
            (DELAY, "t_{pd}", upto(11.0, 19.0), "ns"),
        ],
    },
    Product {
        category: "interface_isolator_switch",
        title: w(
            "8-Channel Analog Multiplexer",
            "8通道模拟多路复用器",
            "8チャネルアナログマルチプレクサ",
            "8-Kanal-Analogmultiplexer",
        ),
        packs: &[In(Family::So, 16, 16), In(Family::Qfn, 16, 16)],
        supply: ("V_{DD}", MID_V),
        pins: "COM:b:data EN:i:en A#3:i:addr S#8:b:data",
        amps: &[],
        extra: &[(words::ON_RESISTANCE, "R_{ON}", upto(4.5, 9.0), "Ω")],
    },
    Product {
        category: "timer_clock",
        title: w(
            "Real-Time Clock with Calendar",
            "带日历的实时时钟",
            "カレンダ付きリアルタイムクロック",
            "Echtzeituhr mit Kalender",
        ),
        packs: &[In(Family::So, 8, 8), In(Family::Son, 8, 10)],
        supply: ("V_{CC}", LOW_V),
        pins: "SDA:b:sda SCL:i:scl X1:a:xin X2:a:xout V_{BAT}:p:bat !INT:o:irq CLKO:o:clkout",
        amps: &[],
        extra: &[(FREQ, "f_{OSC}", typ(32.768), "kHz")],
    },
    Product {
        category: "timer_clock",
        title: w(
            "Low-Jitter Clock Buffer",
            "低抖动时钟缓冲器",
            "低ジッタクロックバッファ",
            "Taktpuffer mit geringem Jitter",
        ),
        packs: &[In(Family::So, 14, 20), In(Family::Qfn, 16, 32)],
        supply: ("V_{DD}", LOW_V),
        pins: "CLKIN:i:clk OE:i:en SEL:i:sel Q#12:o:clkout",
        amps: &[],
        extra: &[
            (FREQ, "f_{IN}", max(220.0), "MHz"),
            (JITTER, "t_{jit}", upto(0.9, 2.4), "ps"),
        ],
    },
    Product {
        category: "memory_flash_eeprom_sram",
        title: w(
            "Serial EEPROM",
            "串行EEPROM",
            "シリアルEEPROM",
            "Serielles EEPROM",
        ),
        packs: &[In(Family::So, 8, 8), In(Family::Son, 8, 8)],
        supply: ("V_{CC}", LOW_V),
        pins: "SDA:b:sda SCL:i:scl WP:i:in A#3:i:addr",
        amps: &[],
        extra: &[(FREQ, "f_{SCL}", max(1000.0), "kHz")],
    },
    Product {
        category: "memory_dram_managed",
        title: w(
            "Double Data Rate SDRAM",
            "双倍数据速率SDRAM",
            "ダブルデータレートSDRAM",
            "SDRAM mit doppelter Datenrate",
        ),
        packs: &[Grid(9, 10)],
        supply: ("V_{DD}", &[1.6, 1.8, 2.2]),
        pins: "CK:i:clk !CK:i:clk CKE:i:en !CS:i:cs !RAS:i:cmd !CAS:i:cmd !WE:i:cmd ODT:i:in !RESET:i:rst ZQ:a:prog V_{REFCA}:a:ref V_{REFDQ}:a:ref LDM:i:in UDM:i:in LDQS:b:clk UDQS:b:clk BA#3:i:addr A#15:i:addr DQ#16:b:data",
        amps: &[],
        extra: &[(FREQ, "f_{CK}", max(933.0), "MHz")],
    },
    Product {
        category: "memory_dram_managed",
        title: w(
            "Managed Flash Memory with Controller",
            "带控制器的嵌入式闪存",
            "コントローラ内蔵フラッシュメモリ",
            "Flash-Speicher mit integriertem Controller",
        ),
        packs: &[Grid(11, 13)],
        supply: ("V_{CC}", &[4.3, 4.6]),
        pins: "CLK:i:clk CMD:b:cmd !RST:i:rst DS:o:clkout V_{CCQ}:p:vin V_{DDI}:a:dec DAT#8:b:data",
        amps: &[],
        extra: &[(FREQ, "f_{CLK}", max(200.0), "MHz")],
    },
    Product {
        category: "rf_wireless_ic",
        title: w(
            "2.4 GHz Transceiver",
            "2.4 GHz收发器",
            "2.4 GHz帯トランシーバ",
            "Transceiver für 2,4 GHz",
        ),
        packs: &[In(Family::Qfn, 20, 48)],
        supply: ("V_{DD}", LOW_V),
        pins: "ANT:a:rf XC1:a:xin XC2:a:xout SCK:i:scl MOSI:i:sdi MISO:o:sdo !CSN:i:cs !IRQ:o:irq DEC#3:a:dec GPIO#24:b:gpio",
        amps: &[],
        extra: &[
            (TX_POWER, "P_{TX}", max(7.0), "dBm"),
            (SENSITIVITY, "P_{RX}", typ(-94.0), "dBm"),
        ],
    },
    Product {
        category: "rf_wireless_ic",
        title: w(
            "Low-Noise RF Amplifier",
            "射频低噪声放大器",
            "高周波低雑音アンプ",
            "Rauscharmer HF-Verstärker",
        ),
        packs: &[In(Family::Son, 6, 8), In(Family::Sot, 6, 6)],
        supply: ("V_{CC}", LOW_V),
        pins: "RFIN:a:rf RFOUT:o:out EN:i:en BIAS:a:prog",
        amps: &[],
        extra: &[],
    },
    Product {
        category: "sensor",
        title: w(
            "Digital Temperature Sensor",
            "数字温度传感器",
            "デジタル温度センサ",
            "Digitaler Temperatursensor",
        ),
        packs: &[In(Family::So, 8, 8), In(Family::Son, 6, 8), In(Family::Sot, 6, 6)],
        supply: ("V_{DD}", LOW_V),
        pins: "SDA:b:sda SCL:i:scl ALERT:o:irq A#3:i:addr",
        amps: &[],
        extra: &[(ACCURACY, "ΔT", upto(0.3, 0.8), "°C")],
    },
    Product {
        category: "sensor",
        title: w(
            "Three-Axis Acceleration Sensor",
            "三轴加速度传感器",
            "3軸加速度センサ",
            "Dreiachsiger Beschleunigungssensor",
        ),
        packs: &[In(Family::Qfn, 12, 16)],
        supply: ("V_{DD}", LOW_V),
        pins: "SDA:b:sda SCL:i:scl !CS:i:cs SDO:o:sdo V_{DDIO}:p:vin INT#2:o:irq",
        amps: &[],
        extra: &[(RESOLUTION, "N", typ(14.0), "bit")],
    },
    Product {
        category: "audio_video",
        title: w(
            "Class-D Stereo Amplifier",
            "D类立体声功率放大器",
            "D級ステレオアンプ",
            "Stereo-Verstärker der Klasse D",
        ),
        packs: &[In(Family::So, 16, 28), In(Family::Qfn, 20, 32)],
        supply: ("PV_{DD}", MID_V),
        pins: "OUTL+:o:spk OUTL−:o:spk OUTR+:o:spk OUTR−:o:spk INL:a:ain INR:a:ain !MUTE:i:mute !SD:i:en GAIN#2:i:sel",
        amps: &[],
        extra: &[(DISTORTION, "THD+N", typ(0.08), "%")],
    },
    Product {
        category: "audio_video",
        title: w(
            "Stereo Audio Codec",
            "立体声音频编解码器",
            "ステレオオーディオコーデック",
            "Stereo-Audio-Codec",
        ),
        packs: &[In(Family::Qfn, 24, 48)],
        supply: ("AV_{DD}", LOW_V),
        pins: "MCLK:i:clk BCLK:b:clk LRCK:b:clk DACDAT:i:sdi ADCDAT:o:sdo SDA:b:sda SCL:i:scl VMID:a:ref LOUT:a:aout ROUT:a:aout MICBIAS:a:ref LIN#3:a:ain RIN#3:a:ain",
        amps: &[],
        extra: &[(DISTORTION, "THD+N", typ(0.006), "%")],
    },
];

fn text(word: &str) -> T {
    if word == "gnd" {
        return words::SUPPLIES[0].text;
    }
    TEXTS
        .iter()
        .find(|t| t.0 == word)
        .unwrap_or_else(|| panic!("no text for {word}"))
        .1
}

fn kind(letter: &str) -> Kind {
    match letter {
        "i" => Kind::In,
        "o" => Kind::Out,
        "b" => Kind::Io,
        "p" => Kind::Power,
        "g" => Kind::Ground,
        "a" => Kind::Analog,
        other => unreachable!("no kind {other}"),
    }
}

struct Spec {
    /// With `#` where the channel goes.
    name: &'static str,
    kind: Kind,
    text: T,
    channels: usize,
}

fn specs(p: &Product) -> Vec<Spec> {
    p.pins
        .split_whitespace()
        .map(|s| {
            let f: Vec<&'static str> = s.split(':').collect();
            let [name, k, t] = f[..] else {
                panic!("{s}: name, kind and text")
            };
            // The number behind the last `#` is a count, unless that `#` is the only one: `Q#8`, `#A#4`, `IN#+#2`.
            let (stem, channels) = match name.rsplit_once('#') {
                Some((a, n)) => (a, n.parse().expect("a count of channels")),
                None => (name, 0),
            };
            let name = if channels > 0 && !stem.contains('#') {
                &name[..=stem.len()]
            } else {
                stem
            };
            Spec {
                name,
                kind: kind(k),
                text: text(t),
                channels,
            }
        })
        .collect()
}

/// `n` signals: supplies, then what the part cannot do without, then channels as far as they fit.
fn fill(ctx: &mut Ctx, p: &Product, n: usize) -> Vec<Signal> {
    let supply = words::SUPPLIES[3].text;
    let ground = &words::SUPPLIES[0];
    let mut runs: Vec<Vec<Signal>> = Vec::new();
    for i in 0..1 + n / 25 {
        if i == 0 || ctx.flip(0.8) {
            let s = ctx.signal(p.supply.0, Kind::Power, &supply);
            runs.push(vec![s]);
        }
        runs.push(vec![entry(ctx, ground, None)]);
    }
    let mut left = n - runs.len();
    let from = usize::from(ctx.flip(0.75));
    for s in specs(p) {
        let want = s.channels.max(1);
        // Two of three phases are no part of this kind; only long rows of alike outputs may end early.
        let take = if want > left && want <= 8 {
            0
        } else {
            want.min(left)
        };
        let run: Vec<Signal> = (0..take)
            .map(|i| {
                let name = s.name.replace('#', &(i + from).to_string());
                ctx.signal(&name, s.kind, &s.text)
            })
            .collect();
        left -= take;
        if !run.is_empty() {
            runs.push(run);
        }
    }
    let mut more = 0;
    while left > 0 {
        let s = match (n > 60, more % 3) {
            (true, 0) => entry(ctx, ground, None),
            (true, 1) => ctx.signal(p.supply.0, Kind::Power, &supply),
            _ => ctx.signal("NC", Kind::None, &words::NOT_CONNECTED),
        };
        runs.push(vec![s]);
        more += 1;
        left -= 1;
    }
    ctx.rng.shuffle(&mut runs);
    runs.concat()
}

fn rows(ctx: &mut Ctx, p: &Product) -> Rows {
    let mut r = Rows::default();
    let (sym, abs) = (p.supply.0, *ctx.rng.pick(p.supply.1));
    let top = round(abs * ctx.rng.between(0.78, 0.9), 1);
    let low = round(top * ctx.rng.between(0.4, 0.75), 1);
    r.add(
        Tab::Abs,
        "supply_voltage",
        ABS,
        words::SUPPLY,
        sym,
        [Some(-0.3), N, Some(abs)],
        "V",
    );
    r.add(
        Tab::Abs,
        "",
        ABS,
        words::INPUT,
        "V_{I}",
        [Some(-0.3), N, Some(round(abs - 0.3, 1))],
        "V",
    );
    let amps = (!p.amps.is_empty()).then(|| *ctx.rng.pick(p.amps));
    if let Some(a) = amps {
        r.add(
            Tab::Abs,
            "",
            ABS,
            words::OUTPUT_CURRENT,
            "I_{O}",
            [N, N, Some(round(a * 1.6, 3))],
            "A",
        );
    }
    let power = ctx.rng.range(38, 190) as f64 * 10.0;
    r.add(
        Tab::Abs,
        "",
        ABS,
        words::DISSIPATION,
        "P_{D}",
        [N, N, Some(power)],
        "mW",
    )
    .conditions
    .push(at(TA, 25.0, "°C"));
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    solder(ctx, &mut r);
    r.add(
        Tab::Rec,
        "supply_voltage",
        REC,
        words::SUPPLY,
        sym,
        [Some(low), N, Some(top)],
        "V",
    );
    if let Some(a) = amps {
        r.add(
            Tab::Rec,
            "output_current",
            REC,
            words::OUTPUT_CURRENT,
            "I_{O}",
            [N, N, Some(a)],
            "A",
        );
    }
    ambient(ctx, &mut r, Tab::Rec);
    let iq = ctx.rng.range(12, 480) as f64;
    r.add(
        Tab::Char,
        "",
        GUA,
        words::QUIESCENT,
        "I_{Q}",
        [N, Some(iq), Some((iq * 1.7).round())],
        "µA",
    )
    .conditions
    .push(at(sym, top, "V"));
    // The same product is never twice as fast: its figures move by a tenth.
    let by = ctx.rng.between(0.9, 1.1);
    // The class of memories asks for the clock as an operating range, wherever the sheet prints it.
    let memory = p.category.starts_with("memory");
    for (t, symbol, v, unit) in p.extra {
        let (quantity, basis) = if memory && t.en == FREQ.en {
            ("clock_frequency", REC)
        } else {
            ("", GUA)
        };
        let digits = if v.iter().flatten().any(|x| x.abs() < 1.0) {
            3
        } else {
            1
        };
        let fixed = matches!(*unit, "bit" | "V") || *unit == "kHz" && v[1] == Some(32.768);
        let v = v.map(|x| x.map(|x| if fixed { x } else { round(x * by, digits) }));
        r.add(Tab::Char, quantity, basis, *t, symbol, v, unit);
    }
    r
}

fn package(ctx: &mut Ctx, p: &Product) -> Package {
    let l = scheme(ctx);
    match *ctx.rng.pick(&p.packs.iter().collect::<Vec<_>>()) {
        In(family, min, max) => package::from_table(
            &mut ctx.rng,
            &Want {
                family: *family,
                min: *min,
                max: *max,
            },
            l,
            false,
        ),
        Grid(a, b) => {
            let side = ctx.rng.range(*a, *b) as u32;
            package::large_grid(&mut ctx.rng, l, side)
        }
    }
}

/// One part of the category, on one package or two.
pub fn make(ctx: &mut Ctx, category: &str) -> Made {
    let of: Vec<&Product> = PRODUCTS.iter().filter(|p| p.category == category).collect();
    let p = *ctx.rng.pick(&of);
    let mut packages = vec![package(ctx, p)];
    if p.packs.len() > 1 && ctx.flip(0.35) {
        let q = package(ctx, p);
        if q.printed != packages[0].printed && q.terminals.abs_diff(packages[0].terminals) < 9 {
            packages.push(q);
        }
    }
    packages.sort_by_key(|p| std::cmp::Reverse(p.terminals));
    let n = packages[0].terminals as usize;
    let base = fill(ctx, p, n);
    let vs = variants(ctx, packages, base);
    let (drawing, text) = (ctx.flip(0.75), n <= 100 && ctx.flip(0.85));
    let g = pin_groups(ctx, &vs, drawing, text);
    let r = rows(ctx, p);
    let class = if category.starts_with("memory") {
        "memory"
    } else {
        "ic"
    };
    whole(ctx, class, p.title, vs, r, g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_counted_and_names_keep_their_place() {
        let of = |pins| {
            let p = Product {
                pins,
                ..PRODUCTS_FOR_TESTS
            };
            specs(&p)
                .into_iter()
                .map(|s| (s.name, s.channels))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            of("Q#8:o:out #A#4:i:in IN#+#2:a:inp EN:i:en"),
            [("Q#", 8), ("#A", 4), ("IN#+", 2), ("EN", 0)]
        );
    }

    const PRODUCTS_FOR_TESTS: Product = Product {
        category: "logic",
        title: words::NOT_CONNECTED,
        packs: &[],
        supply: ("V_{CC}", LOW_V),
        pins: "",
        amps: &[],
        extra: &[],
    };

    #[test]
    fn every_product_has_its_texts_and_an_outline() {
        for p in PRODUCTS {
            assert!(!specs(p).is_empty());
            for pack in p.packs {
                if let In(family, min, max) = pack {
                    let mut rng = Rng::stream(1, "outline");
                    let want = Want {
                        family: *family,
                        min: *min,
                        max: *max,
                    };
                    package::from_table(&mut rng, &want, Letters::Jedec, false);
                }
            }
        }
    }
}
