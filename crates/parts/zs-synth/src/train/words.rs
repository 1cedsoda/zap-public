//! The words of the training sheets in five languages. Every sentence is our own.
//!
//! `seen` tells for which language a term was found, letter by letter, in a real document: `z`, `j`, `d` for Chinese,
//! Japanese, German. Searched were public data sheets and catalogues of makers (Japanese: Kamaya, ROHM, Toshiba,
//! Shindengen, Panasonic, Omron, Murata, Chemi-Con, NDK, KDS; Chinese: Liz, Fenghua, EG Micro, TP4056; German: Fischer
//! Elektronik, nVent, Finder, Panasonic, Infineon, Diotec) and `data/truth/GUIDELINE.md`. That a term occurs there does
//! not prove that it is the usual one. A missing letter means: not found, written from knowledge of the language.

use super::tables::Mount;
use crate::part::Kind;
use crate::rng::Rng;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    En,
    Zh,
    /// Chinese with English beside it.
    Bi,
    Ja,
    De,
}

impl Lang {
    /// As in the plan and the manifest.
    pub fn name(self) -> &'static str {
        ["en", "zh", "zh+en", "ja", "de"][self as usize]
    }

    /// The language of the running text.
    pub fn code(self) -> &'static str {
        ["en", "zh", "zh", "ja", "de"][self as usize]
    }

    pub fn han(self) -> bool {
        matches!(self, Lang::Zh | Lang::Bi | Lang::Ja)
    }
}

/// One term. English may hold several wordings, separated by `|`, of which a style takes one.
#[derive(Clone, Copy, Debug)]
pub struct T {
    pub en: &'static str,
    pub zh: &'static str,
    pub ja: &'static str,
    pub de: &'static str,
    pub seen: &'static str,
}

const fn t(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str, seen: &'static str) -> T {
    T { en, zh, ja, de, seen }
}

impl T {
    pub fn english(&self, k: usize) -> &'static str {
        let n = self.en.split('|').count();
        self.en.split('|').nth(k % n).unwrap_or(self.en)
    }

    /// In one language; the bilingual sheets put the two together themselves.
    pub fn one(&self, lang: Lang, k: usize) -> &'static str {
        match lang {
            Lang::En => self.english(k),
            Lang::Zh | Lang::Bi => self.zh,
            Lang::Ja => self.ja,
            Lang::De => self.de,
        }
    }
}

macro_rules! terms {
    ($($name:ident = $en:literal, $zh:literal, $ja:literal, $de:literal, $seen:literal;)*) => {
        $(pub const $name: T = t($en, $zh, $ja, $de, $seen);)*
        /// Every term with its name, for the list of what was not checked.
        pub const TERMS: &[(&str, T)] = &[$((stringify!($name), $name)),*];
    };
}

terms! {
    FEATURES = "Features|Features and benefits|Key features|Product highlights", "特点", "特長", "Eigenschaften", "jd";
    APPLICATIONS = "Applications|Typical applications|Target applications", "应用", "用途", "Anwendungen", "zjd";
    DESCRIPTION = "Description|General description|Overview|Product summary", "概述", "概要", "Beschreibung", "jd";
    CONTENTS = "Contents|Table of contents", "目录", "目次", "Inhalt", "zjd";
    PINOUT = "Pin configuration|Pin assignment|Pinning information|Connection diagram|Terminal layout", "引脚排列", "端子配置", "Anschlussbelegung", "jd";
    PINS = "Pin description|Pin functions|Terminal functions|Signal description", "引脚说明", "端子説明", "Anschlussfunktionen", "j";
    ABS = "Absolute maximum ratings|Limiting values|Maximum ratings|Absolute ratings", "极限参数", "絶対最大定格", "Grenzwerte", "zjd";
    REC = "Recommended operating conditions|Operating conditions|Normal operating range", "推荐工作条件", "推奨動作条件", "Empfohlene Betriebsbedingungen", "zj";
    CHARACTERISTICS = "Electrical characteristics|Characteristics|Electrical specifications", "电气特性", "電気的特性", "Kennwerte", "zjd";
    SPECIFICATIONS = "Specifications|General specifications|Technical data|Ratings", "规格", "仕様", "Technische Daten", "zjd";
    CURVES = "Typical characteristics|Typical performance curves|Characteristic curves", "典型特性曲线", "代表特性", "Typische Kennlinien", "";
    ORDERING = "Ordering information|Order codes|Available options|How to order", "订购信息", "発注情報", "Bestellangaben", "z";
    OUTLINE = "Package outline|Mechanical data|Package dimensions|Outline drawing|Dimensions", "封装尺寸", "外形寸法", "Maße", "zjd";
    LAND = "Recommended land pattern|Suggested pad layout|Recommended footprint|PCB layout", "推荐焊盘", "推奨ランドパターン", "Empfohlenes Lötpad", "z";
    TAPE = "Tape and reel information|Packing|Taping specification", "编带包装", "テーピング仕様", "Verpackung", "zjd";
    MARKING = "Marking|Device marking|Top marking", "丝印", "標印", "Stempelung", "j";
    REVISIONS = "Revision history|Document history|Change record", "版本记录", "改訂履歴", "Änderungsverlauf", "j";
    LEGAL = "Legal information|Important notice|Disclaimer", "声明", "ご注意", "Rechtliche Hinweise", "j";
    CIRCUIT = "Typical application|Application circuit|Typical application circuit|Test circuit", "典型应用电路", "応用回路例", "Anwendungsschaltung", "zj";
    INFORMATION = "Application information|Functional description|Theory of operation", "功能说明", "機能説明", "Funktionsbeschreibung", "d";
    REGISTERS = "Register map|Register description", "寄存器说明", "レジスタ説明", "Registerbeschreibung", "";
    FAMILY = "Selection guide|Product family|Device comparison", "选型表", "品種一覧", "Typenübersicht", "z";
    BLOCK = "Block diagram|Functional block diagram|Simplified schematic", "功能框图", "ブロック図", "Blockschaltbild", "j";
    SOLDERING = "Soldering|Reflow profile|Handling and soldering", "焊接条件", "はんだ付け条件", "Lötbedingungen", "jd";
    SCHEME = "Part number code|Part numbering|Type designation|How to order", "型号命名规则", "形名の構成", "Typenschlüssel", "jd";
    QUICK = "Key data|At a glance|Quick reference data|Product summary", "主要参数", "主要仕様", "Kurzdaten", "";
    SIZES = "Sizes and dimensions|Dimensions|Case sizes", "外形尺寸", "外形寸法", "Baugrößen und Maße", "zj";
    RELIABILITY = "Reliability tests|Test conditions|Environmental tests", "可靠性试验", "信頼性試験", "Zuverlässigkeitsprüfungen", "j";
    TIMING = "Timing characteristics|Switching characteristics|AC characteristics", "时序特性", "スイッチング特性", "Schaltzeiten", "j";
    MECHANICS = "Mechanical data|Mechanical characteristics|Mechanical properties", "机械特性", "機械的特性", "Mechanische Daten", "";

    PIN = "Pin|Pin no.|Terminal", "引脚", "端子番号", "Pin", "zd";
    NAME = "Name|Symbol|Pin name", "名称", "端子名", "Name", "zjd";
    TYPE = "Type|I/O|Direction", "类型", "入出力", "Art", "zjd";
    FUNCTION = "Description|Function", "功能说明", "機能", "Funktion", "jd";
    PARAMETER = "Parameter|Characteristic|Item|Property", "参数", "項目", "Parameter", "zjd";
    SYMBOL = "Symbol|Sym.", "符号", "記号", "Symbol", "zjd";
    CONDITIONS = "Conditions|Test conditions|Condition", "条件", "条件", "Bedingung", "zjd";
    MIN = "Min|Min.|MIN|Minimum", "最小值", "最小", "Min.", "zjd";
    TYP = "Typ|Typ.|TYP|Typical", "典型值", "標準", "Typ.", "zjd";
    MAX = "Max|Max.|MAX|Maximum", "最大值", "最大", "Max.", "zjd";
    VALUE = "Value|Rating|Limit", "数值", "定格値", "Wert", "jd";
    UNIT = "Unit|Units", "单位", "単位", "Einheit", "zjd";
    SERIES = "Series|Type|Product type", "系列", "シリーズ", "Baureihe", "";
    ORDER_CODE = "Order code|Orderable part|Part number|Type number|Ordering code", "订货型号", "形名", "Bestellnummer", "jd";
    PACKAGE = "Package|Case|Package type", "封装", "パッケージ", "Gehäuse", "zjd";
    PIN_COUNT = "Pins|Lead count|No. of pins", "引脚数", "端子数", "Anschlüsse", "jd";
    PACKING = "Packing|Delivery form|Shipping|Quantity", "包装", "包装", "Verpackung", "zjd";
    SIZE = "Size|Case size|Size code", "尺寸代码", "サイズ", "Baugröße", "j";
    POLES = "Positions|No. of contacts|Circuits", "极数", "極数", "Polzahl", "jd";
    REVISION = "Revision|Rev.|Version", "版本", "版", "Ausgabe", "zjd";
    DATE = "Date|Release date", "日期", "日付", "Datum", "zjd";
    CHANGE = "Change|Description of change|Modifications", "更改内容", "変更内容", "Änderung", "jd";

    TOP_VIEW = "Top view|(Top view)|TOP VIEW", "顶视图", "上面図", "Ansicht von oben", "zd";
    BOTTOM_VIEW = "Bottom view|(Bottom view)|BOTTOM VIEW", "底视图", "下面図", "Ansicht von unten", "zd";
    UNIT_MM = "Dimensions in millimetres|All dimensions in mm|Unit: mm|(mm)", "单位：毫米", "単位：mm", "Maße in mm", "j";
    UNIT_MM_INCH = "Dimensions in millimetres (inches)|Unit: mm (inch)", "单位：毫米（英寸）", "単位：mm（インチ）", "Maße in mm (Zoll)", "";

    SUPPLY = "Supply voltage|Supply voltage range|Power supply voltage", "电源电压", "電源電圧", "Versorgungsspannung", "zjd";
    INPUT = "Input voltage|Voltage on any pin|Voltage at logic inputs", "输入电压", "入力電圧", "Eingangsspannung", "zjd";
    MODULE_INPUT = "Input voltage|Input voltage range|DC input voltage", "输入电压", "入力電圧", "Eingangsspannung", "zjd";
    OUTPUT_CURRENT = "Output current|Continuous output current", "输出电流", "出力電流", "Ausgangsstrom", "zj";
    OUTPUT_VOLTAGE = "Output voltage|Nominal output voltage", "输出电压", "出力電圧", "Ausgangsspannung", "jd";
    DISSIPATION = "Power dissipation|Total power dissipation", "耗散功率", "許容損失", "Verlustleistung", "jd";
    JUNCTION = "Junction temperature|Maximum junction temperature|Operating junction temperature", "结温", "接合部温度", "Sperrschichttemperatur", "jd";
    STORAGE = "Storage temperature|Storage temperature range", "储存温度", "保存温度", "Lagerungstemperatur", "zjd";
    AMBIENT = "Ambient temperature|Operating ambient temperature|Operating temperature range", "工作环境温度", "動作周囲温度", "Umgebungstemperatur", "d";
    OPERATING = "Operating temperature range|Operating temperature|Temperature range", "使用温度范围", "使用温度範囲", "Betriebstemperatur", "zj";
    QUIESCENT = "Quiescent current|Supply current|Operating current", "静态电流", "消費電流", "Ruhestrom", "zj";
    THRESHOLD_HIGH = "Input high level|High-level input voltage", "输入高电平", "Hレベル入力電圧", "Eingangspegel High", "";
    THRESHOLD_LOW = "Input low level|Low-level input voltage", "输入低电平", "Lレベル入力電圧", "Eingangspegel Low", "";
    DRAIN_SOURCE = "Drain-source voltage", "漏源电压", "ドレイン・ソース間電圧", "Drain-Source-Spannung", "j";
    GATE_SOURCE = "Gate-source voltage", "栅源电压", "ゲート・ソース間電圧", "Gate-Source-Spannung", "j";
    DRAIN = "Drain current|Continuous drain current|Drain current, DC", "漏极电流", "ドレイン電流", "Drainstrom", "jd";
    DRAIN_PULSED = "Pulsed drain current|Drain current, pulsed", "脉冲漏极电流", "ドレイン電流（パルス）", "Drainstrom, gepulst", "j";
    ON_RESISTANCE = "Drain-source on-resistance|On-state resistance|Static drain-source on-resistance", "导通电阻", "オン抵抗", "Einschaltwiderstand", "jd";
    GATE_THRESHOLD = "Gate threshold voltage", "阈值电压", "ゲートしきい値電圧", "Gate-Schwellenspannung", "jd";
    COLLECTOR_EMITTER = "Collector-emitter voltage", "集电极-发射极电压", "コレクタ・エミッタ間電圧", "Kollektor-Emitter-Spannung", "jd";
    EMITTER_BASE = "Emitter-base voltage", "发射极-基极电压", "エミッタ・ベース間電圧", "Emitter-Basis-Spannung", "jd";
    COLLECTOR = "Collector current|Collector current, DC", "集电极电流", "コレクタ電流", "Kollektorstrom", "jd";
    GAIN = "DC current gain", "直流电流增益", "直流電流増幅率", "Gleichstromverstärkung", "j";
    REVERSE = "Repetitive peak reverse voltage|Peak repetitive reverse voltage|DC blocking voltage", "反向重复峰值电压", "繰り返しピーク逆電圧", "Periodische Spitzensperrspannung", "";
    REVERSE_LED = "Reverse voltage", "反向电压", "逆電圧", "Sperrspannung", "jd";
    FORWARD = "Average forward current|Forward current|Continuous forward current", "正向电流", "順電流", "Durchlassstrom", "jd";
    SURGE = "Non-repetitive peak forward surge current|Peak forward surge current", "正向浪涌电流", "非繰り返しピーク順電流", "Stoßstrom", "d";
    FORWARD_VOLTAGE = "Forward voltage|Forward voltage drop", "正向压降", "順電圧", "Durchlass-Spannung", "jd";
    REVERSE_CURRENT = "Reverse current|Reverse leakage current", "反向漏电流", "逆電流", "Sperrstrom", "jd";
    RATED_VOLTAGE = "Rated voltage|Voltage rating|Working voltage", "额定电压", "定格電圧", "Nennspannung", "zjd";
    MAX_WORKING = "Maximum working voltage|Limiting element voltage", "最大工作电压", "最高使用電圧", "Höchste Betriebsspannung", "z";
    RATED_CURRENT = "Rated current|Current rating", "额定电流", "定格電流", "Nennstrom", "zjd";
    RATED_POWER = "Rated power|Power rating|Rated dissipation", "额定功率", "定格電力", "Belastbarkeit", "zjd";
    CONTACT_RESISTANCE = "Contact resistance", "接触电阻", "接触抵抗", "Durchgangswiderstand", "zjd";
    INSULATION = "Insulation resistance", "绝缘电阻", "絶縁抵抗", "Isolationswiderstand", "zjd";
    WITHSTAND = "Withstanding voltage|Dielectric strength", "耐电压", "耐電圧", "Prüfspannung", "zjd";
    COIL_VOLTAGE = "Nominal coil voltage|Coil voltage", "线圈额定电压", "コイル定格電圧", "Spulennennspannung", "jd";
    COIL_RESISTANCE = "Coil resistance", "线圈电阻", "コイル抵抗", "Spulenwiderstand", "jd";
    RELEASE = "Release voltage|Drop-out voltage", "释放电压", "復帰電圧", "Abfallspannung", "";
        BLANK = "Blank", "空白", "無記号", "Ohne", "";
    OPERATE = "Operate voltage|Pick-up voltage", "吸合电压", "動作電圧", "Ansprechspannung", "";
    LIFE = "Mechanical life|Mechanical endurance", "机械寿命", "機械的寿命", "Mechanische Lebensdauer", "jd";
    FORCE = "Operating force|Actuating force", "操作力", "操作力", "Betätigungskraft", "";
    RESISTANCE = "Resistance|Resistance range", "阻值范围", "抵抗値範囲", "Widerstandsbereich", "zj";
    TOLERANCE = "Tolerance", "允许偏差", "許容差", "Toleranz", "zjd";
    TCR = "Temperature coefficient|TCR", "温度系数", "抵抗温度係数", "Temperaturkoeffizient", "zj";
    DIELECTRIC = "Temperature characteristic|Dielectric", "温度特性", "温度特性", "Temperaturcharakteristik", "";
    CAPACITANCE = "Capacitance|Capacitance range|Nominal capacitance", "电容量", "静電容量", "Kapazität", "jd";
    LOSS = "Dissipation factor", "损耗角正切", "誘電正接", "Verlustfaktor", "j";
    INDUCTANCE = "Inductance", "电感量", "インダクタンス", "Induktivität", "zjd";
    IMPEDANCE = "Impedance at 100 MHz", "阻抗（100 MHz）", "インピーダンス（100 MHz）", "Impedanz bei 100 MHz", "";
    DCR = "DC resistance", "直流电阻", "直流抵抗", "Gleichstromwiderstand", "zjd";
    FREQUENCY = "Nominal frequency|Frequency", "标称频率", "公称周波数", "Nennfrequenz", "j";
    LOAD = "Load capacitance", "负载电容", "負荷容量", "Lastkapazität", "zj";
    ESR = "Equivalent series resistance", "等效串联电阻", "等価直列抵抗", "Ersatzserienwiderstand", "j";
    DRIVE = "Drive level", "激励功率", "励振レベル", "Ansteuerleistung", "j";
    LUMINOUS = "Luminous intensity", "发光强度", "光度", "Lichtstärke", "d";
    WAVELENGTH = "Dominant wavelength", "主波长", "主波長", "Dominante Wellenlänge", "";
    VIEWING = "Viewing angle", "发光角度", "指向角", "Abstrahlwinkel", "d";
    TRANSFER = "Current transfer ratio", "电流传输比", "変換効率", "Stromübertragungsverhältnis", "j";
    ISOLATION = "Isolation voltage", "隔离电压", "絶縁耐圧", "Isolationsspannung", "d";
    EFFICIENCY = "Efficiency", "效率", "効率", "Wirkungsgrad", "j";
    SOLDER_TEMPERATURE = "Lead temperature, soldering 10 s|Soldering temperature (10 s)", "焊接温度（10 s）", "はんだ付け温度（10 s）", "Löttemperatur (10 s)", "";
}

/// Reels, tubes, trays: the English and the local text.
pub const PACKINGS: [T; 5] = [
    t(
        "Tape and reel, 3000",
        "卷带 3000只",
        "テーピング 3000個",
        "Gurt auf Rolle, 3000 Stück",
        "",
    ),
    t(
        "Tape and reel, 5000",
        "卷带 5000只",
        "テーピング 5000個",
        "Gurt auf Rolle, 5000 Stück",
        "",
    ),
    t("Tube, 75", "管装 75只", "スティック 75個", "Stange, 75 Stück", ""),
    t("Tray, 160", "托盘 160只", "トレイ 160個", "Tray, 160 Stück", ""),
    t("Bulk, 500", "散装 500只", "バルク 500個", "Lose, 500 Stück", ""),
];

pub struct Entry {
    pub name: &'static str,
    pub kind: Kind,
    pub text: T,
}

const fn e(
    name: &'static str,
    kind: Kind,
    en: &'static str,
    zh: &'static str,
    ja: &'static str,
    de: &'static str,
) -> Entry {
    Entry {
        name,
        kind,
        text: t(en, zh, ja, de, ""),
    }
}

pub const SUPPLIES: [Entry; 7] = [
    e("GND", Kind::Ground, "Ground.", "地", "グランド", "Masse"),
    e(
        "V_{DD}",
        Kind::Power,
        "Main supply. Bypass close to the pin.",
        "主电源",
        "主電源",
        "Hauptversorgung",
    ),
    e(
        "V_{SS}",
        Kind::Ground,
        "Ground of the core.",
        "内核地",
        "コアのグランド",
        "Masse des Kerns",
    ),
    e(
        "V_{CC}",
        Kind::Power,
        "Positive supply.",
        "正电源",
        "正電源",
        "Positive Versorgung",
    ),
    e(
        "AGND",
        Kind::Ground,
        "Analog ground.",
        "模拟地",
        "アナロググランド",
        "Analoge Masse",
    ),
    e(
        "V_{IO}",
        Kind::Power,
        "Supply of the digital interface.",
        "数字接口电源",
        "デジタルI/O電源",
        "Versorgung der digitalen Schnittstelle",
    ),
    e(
        "V_{DDA}",
        Kind::Power,
        "Supply of the analog part.",
        "模拟电源",
        "アナログ電源",
        "Analoge Versorgung",
    ),
];

/// Signals by the kind of circuit; `!` marks active low, `#` a channel.
pub const THEMES: [&[Entry]; 7] = [
    &[
        e(
            "EN",
            Kind::In,
            "Enable, active high.",
            "使能端，高电平有效",
            "イネーブル入力",
            "Freigabe, aktiv High",
        ),
        e(
            "FB",
            Kind::Analog,
            "Feedback input.",
            "反馈输入",
            "フィードバック入力",
            "Rückkopplungseingang",
        ),
        e(
            "SW#",
            Kind::Out,
            "Switching node.",
            "开关节点",
            "スイッチング端子",
            "Schaltknoten",
        ),
        e(
            "PGOOD",
            Kind::Out,
            "Open-drain status output.",
            "电源正常指示，开漏输出",
            "パワーグッド出力",
            "Statusausgang, Open Drain",
        ),
        e(
            "SS",
            Kind::Analog,
            "Soft-start capacitor.",
            "软启动电容",
            "ソフトスタート容量接続",
            "Kondensator für den Sanftanlauf",
        ),
        e(
            "COMP",
            Kind::Analog,
            "Loop compensation.",
            "环路补偿",
            "位相補償",
            "Regelkreiskompensation",
        ),
        e(
            "BST#",
            Kind::Analog,
            "Bootstrap capacitor.",
            "自举电容",
            "ブートストラップ容量接続",
            "Bootstrap-Kondensator",
        ),
        e(
            "SYNC",
            Kind::In,
            "External clock input.",
            "外部时钟输入",
            "外部クロック入力",
            "Externer Takteingang",
        ),
        e(
            "VOS#",
            Kind::Analog,
            "Output sense.",
            "输出电压检测",
            "出力電圧検出",
            "Ausgangsspannungsmessung",
        ),
        e(
            "ILIM",
            Kind::Analog,
            "Current limit setting.",
            "限流设定",
            "電流制限設定",
            "Einstellung der Strombegrenzung",
        ),
    ],
    &[
        e(
            "SDA",
            Kind::Io,
            "Serial data.",
            "串行数据",
            "シリアルデータ",
            "Serielle Daten",
        ),
        e(
            "SCL",
            Kind::In,
            "Serial clock.",
            "串行时钟",
            "シリアルクロック",
            "Serieller Takt",
        ),
        e(
            "!INT",
            Kind::Out,
            "Interrupt output.",
            "中断输出",
            "割り込み出力",
            "Interrupt-Ausgang",
        ),
        e(
            "!RST",
            Kind::In,
            "Reset input.",
            "复位输入",
            "リセット入力",
            "Rücksetzeingang",
        ),
        e(
            "ADR0",
            Kind::In,
            "Address select 0.",
            "地址选择0",
            "アドレス設定0",
            "Adresswahl 0",
        ),
        e(
            "ADR1",
            Kind::In,
            "Address select 1.",
            "地址选择1",
            "アドレス設定1",
            "Adresswahl 1",
        ),
        e(
            "GP#",
            Kind::Io,
            "General-purpose port.",
            "通用输入输出口",
            "汎用ポート",
            "Universeller Port",
        ),
        e(
            "CH#",
            Kind::Analog,
            "Measurement channel.",
            "测量通道",
            "測定チャネル",
            "Messkanal",
        ),
    ],
    &[
        e(
            "INA#",
            Kind::Analog,
            "Inverting input.",
            "反相输入",
            "反転入力",
            "Invertierender Eingang",
        ),
        e(
            "INB#",
            Kind::Analog,
            "Non-inverting input.",
            "同相输入",
            "非反転入力",
            "Nichtinvertierender Eingang",
        ),
        e(
            "OUT#",
            Kind::Out,
            "Amplifier output.",
            "放大器输出",
            "アンプ出力",
            "Verstärkerausgang",
        ),
        e(
            "!SHDN",
            Kind::In,
            "Shutdown, active low.",
            "关断控制，低电平有效",
            "シャットダウン入力",
            "Abschaltung, aktiv Low",
        ),
        e(
            "VREF",
            Kind::Analog,
            "Reference voltage.",
            "基准电压",
            "基準電圧",
            "Referenzspannung",
        ),
        e(
            "BIAS",
            Kind::Analog,
            "Bias bypass.",
            "偏置旁路",
            "バイアス端子",
            "Vorspannung",
        ),
    ],
    &[
        e(
            "SCK",
            Kind::In,
            "Serial clock.",
            "串行时钟",
            "シリアルクロック",
            "Serieller Takt",
        ),
        e(
            "MOSI",
            Kind::In,
            "Serial data input.",
            "串行数据输入",
            "シリアルデータ入力",
            "Serieller Dateneingang",
        ),
        e(
            "MISO",
            Kind::Out,
            "Serial data output.",
            "串行数据输出",
            "シリアルデータ出力",
            "Serieller Datenausgang",
        ),
        e(
            "!CS",
            Kind::In,
            "Chip select.",
            "片选",
            "チップセレクト",
            "Bausteinauswahl",
        ),
        e(
            "!FLT",
            Kind::Out,
            "Fault flag.",
            "故障指示",
            "異常検出出力",
            "Fehlermeldung",
        ),
        e(
            "HS#",
            Kind::Out,
            "High-side gate drive.",
            "上管栅极驱动",
            "ハイサイドゲート駆動",
            "Gate-Treiber, High-Side",
        ),
        e(
            "LS#",
            Kind::Out,
            "Low-side gate drive.",
            "下管栅极驱动",
            "ローサイドゲート駆動",
            "Gate-Treiber, Low-Side",
        ),
        e(
            "PH#",
            Kind::Analog,
            "Phase connection.",
            "相线连接",
            "相端子",
            "Phasenanschluss",
        ),
    ],
    &[
        e(
            "RXD#",
            Kind::Out,
            "Receive data.",
            "接收数据",
            "受信データ",
            "Empfangsdaten",
        ),
        e(
            "TXD#",
            Kind::In,
            "Transmit data.",
            "发送数据",
            "送信データ",
            "Sendedaten",
        ),
        e(
            "CANH",
            Kind::Io,
            "Bus line, high.",
            "总线高电平线",
            "バスHライン",
            "Busleitung High",
        ),
        e(
            "CANL",
            Kind::Io,
            "Bus line, low.",
            "总线低电平线",
            "バスLライン",
            "Busleitung Low",
        ),
        e(
            "STB",
            Kind::In,
            "Standby control.",
            "待机控制",
            "スタンバイ制御",
            "Bereitschaftssteuerung",
        ),
        e(
            "WAKE",
            Kind::In,
            "Wake-up input.",
            "唤醒输入",
            "ウェイクアップ入力",
            "Aufweckeingang",
        ),
        e(
            "INH",
            Kind::Out,
            "Regulator control.",
            "稳压器控制",
            "レギュレータ制御",
            "Reglersteuerung",
        ),
    ],
    &[
        e(
            "Q#",
            Kind::Out,
            "Data output.",
            "数据输出",
            "データ出力",
            "Datenausgang",
        ),
        e(
            "D#",
            Kind::In,
            "Data input.",
            "数据输入",
            "データ入力",
            "Dateneingang",
        ),
        e(
            "CLK",
            Kind::In,
            "Clock input.",
            "时钟输入",
            "クロック入力",
            "Takteingang",
        ),
        e(
            "!OE",
            Kind::In,
            "Output enable.",
            "输出使能",
            "出力イネーブル",
            "Ausgangsfreigabe",
        ),
        e(
            "!MR",
            Kind::In,
            "Master reset.",
            "主复位",
            "マスタリセット",
            "Rücksetzen",
        ),
        e(
            "LE",
            Kind::In,
            "Latch enable.",
            "锁存使能",
            "ラッチイネーブル",
            "Übernahmefreigabe",
        ),
    ],
    &[
        e(
            "LED#",
            Kind::Out,
            "Current sink output.",
            "恒流输出",
            "定電流出力",
            "Stromsenke",
        ),
        e(
            "REXT",
            Kind::Analog,
            "Current setting resistor.",
            "电流设定电阻",
            "電流設定抵抗接続",
            "Widerstand zur Stromeinstellung",
        ),
        e(
            "SDI",
            Kind::In,
            "Serial data input.",
            "串行数据输入",
            "シリアルデータ入力",
            "Serieller Dateneingang",
        ),
        e(
            "SDO",
            Kind::Out,
            "Serial data output.",
            "串行数据输出",
            "シリアルデータ出力",
            "Serieller Datenausgang",
        ),
        e(
            "LAT",
            Kind::In,
            "Data latch.",
            "数据锁存",
            "データラッチ",
            "Datenübernahme",
        ),
        e(
            "BLANK",
            Kind::In,
            "Blanks all outputs.",
            "输出消隐",
            "全出力消灯",
            "Schaltet alle Ausgänge dunkel",
        ),
    ],
];

pub const MEMORY: [Entry; 9] = [
    e(
        "A#",
        Kind::In,
        "Address input.",
        "地址输入",
        "アドレス入力",
        "Adresseingang",
    ),
    e(
        "DQ#",
        Kind::Io,
        "Data input/output.",
        "数据输入输出",
        "データ入出力",
        "Datenein-/ausgang",
    ),
    e(
        "!WE",
        Kind::In,
        "Write enable.",
        "写使能",
        "ライトイネーブル",
        "Schreibfreigabe",
    ),
    e(
        "!OE",
        Kind::In,
        "Output enable.",
        "输出使能",
        "出力イネーブル",
        "Ausgangsfreigabe",
    ),
    e(
        "!CE",
        Kind::In,
        "Chip enable.",
        "芯片使能",
        "チップイネーブル",
        "Bausteinfreigabe",
    ),
    e(
        "!LB",
        Kind::In,
        "Lower byte control.",
        "低字节控制",
        "下位バイト制御",
        "Steuerung des unteren Bytes",
    ),
    e(
        "!UB",
        Kind::In,
        "Upper byte control.",
        "高字节控制",
        "上位バイト制御",
        "Steuerung des oberen Bytes",
    ),
    e(
        "RY/!BY",
        Kind::Out,
        "Ready/busy output.",
        "就绪/忙输出",
        "レディ/ビジー出力",
        "Bereit-/Belegt-Ausgang",
    ),
    e(
        "!WP",
        Kind::In,
        "Write protect.",
        "写保护",
        "ライトプロテクト",
        "Schreibschutz",
    ),
];

pub const MODULE: [Entry; 7] = [
    e(
        "+Vin",
        Kind::Power,
        "Positive input.",
        "输入正极",
        "入力（+）",
        "Eingang, positiv",
    ),
    e(
        "−Vin",
        Kind::Power,
        "Negative input.",
        "输入负极",
        "入力（−）",
        "Eingang, negativ",
    ),
    e(
        "+Vout",
        Kind::Power,
        "Positive output.",
        "输出正极",
        "出力（+）",
        "Ausgang, positiv",
    ),
    e(
        "−Vout",
        Kind::Power,
        "Negative output.",
        "输出负极",
        "出力（−）",
        "Ausgang, negativ",
    ),
    e(
        "Ctrl",
        Kind::In,
        "Remote on/off.",
        "遥控开关",
        "リモートON/OFF",
        "Fernabschaltung",
    ),
    e(
        "Trim",
        Kind::Analog,
        "Output adjustment.",
        "输出电压调节",
        "出力電圧調整",
        "Ausgangseinstellung",
    ),
    e(
        "NC",
        Kind::None,
        "Not connected.",
        "空脚",
        "未接続",
        "Nicht belegt",
    ),
];

pub const NOT_CONNECTED: T = t("Not connected.", "空脚", "未接続", "Nicht belegt", "zj");
pub const PAD_TEXT: T = t(
    "Connect to the ground plane.",
    "接地散热",
    "グランドに接続",
    "Mit der Massefläche verbinden",
    "",
);
pub const PAD_NAME: T = t(
    "Exposed pad|EPAD|Thermal pad",
    "散热焊盘",
    "放熱パッド",
    "Wärmepad",
    "",
);

pub const RELAY: [T; 5] = [
    t("Coil", "线圈", "コイル", "Spule", "zjd"),
    t(
        "Common contact",
        "公共触点",
        "共通接点",
        "Gemeinsamer Kontakt",
        "",
    ),
    t(
        "Normally closed contact",
        "常闭触点",
        "ブレーク接点",
        "Öffner",
        "jd",
    ),
    t(
        "Normally open contact",
        "常开触点",
        "メーク接点",
        "Schließer",
        "jd",
    ),
    t("Contact", "触点", "接点", "Kontakt", "jd"),
];

pub const TITLES: [(&str, &[T]); 17] = [
    (
        "ic",
        &[
            t(
                "Synchronous Step-Down Converter",
                "同步降压转换器",
                "同期整流降圧コンバータ",
                "Synchroner Abwärtswandler",
                "",
            ),
            t(
                "Multi-Channel Interface Circuit",
                "多通道接口电路",
                "多チャネルインタフェースIC",
                "Mehrkanaliger Schnittstellenbaustein",
                "",
            ),
            t(
                "Low-Noise Amplifier",
                "低噪声放大器",
                "低雑音アンプ",
                "Rauscharmer Verstärker",
                "",
            ),
            t(
                "Three-Phase Gate Driver",
                "三相栅极驱动器",
                "3相ゲートドライバ",
                "Dreiphasiger Gate-Treiber",
                "",
            ),
            t(
                "Bus Transceiver",
                "总线收发器",
                "バストランシーバ",
                "Bus-Transceiver",
                "",
            ),
            t(
                "Latch with Three-State Outputs",
                "三态输出锁存器",
                "3ステート出力ラッチ",
                "Zwischenspeicher mit Tri-State-Ausgängen",
                "",
            ),
            t(
                "Constant-Current LED Driver",
                "恒流LED驱动器",
                "定電流LEDドライバ",
                "Konstantstrom-LED-Treiber",
                "",
            ),
        ],
    ),
    (
        "large",
        &[
            t(
                "32-Bit Application Controller",
                "32位应用控制器",
                "32ビット制御用IC",
                "32-Bit-Steuerbaustein",
                "",
            ),
            t(
                "Display and Network Processor",
                "显示与网络处理器",
                "表示・通信プロセッサ",
                "Anzeige- und Netzwerkprozessor",
                "",
            ),
        ],
    ),
    (
        "alt",
        &[
            t(
                "Mixed-Signal Microcontroller",
                "混合信号微控制器",
                "ミックスドシグナルマイコン",
                "Mixed-Signal-Mikrocontroller",
                "",
            ),
            t(
                "Low-Power Microcontroller",
                "低功耗微控制器",
                "低消費電力マイコン",
                "Stromsparender Mikrocontroller",
                "",
            ),
        ],
    ),
    (
        "memory",
        &[
            t(
                "Static Random Access Memory",
                "静态随机存储器",
                "スタティックRAM",
                "Statischer Schreib-Lese-Speicher",
                "",
            ),
            t(
                "Parallel Flash Memory",
                "并行闪存",
                "パラレルフラッシュメモリ",
                "Paralleler Flash-Speicher",
                "",
            ),
            t(
                "Serial Flash Memory",
                "串行闪存",
                "シリアルフラッシュメモリ",
                "Serieller Flash-Speicher",
                "",
            ),
        ],
    ),
    (
        "dual",
        &[
            t(
                "Dual N-Channel MOSFET",
                "双N沟道场效应管",
                "デュアルNチャネルMOSFET",
                "Zweifach-N-Kanal-MOSFET",
                "",
            ),
            t(
                "Two-Die Half Bridge",
                "双芯片半桥",
                "2チップハーフブリッジ",
                "Halbbrücke aus zwei Chips",
                "",
            ),
        ],
    ),
    (
        "transistor",
        &[
            t(
                "Silicon Transistor",
                "硅晶体管",
                "シリコントランジスタ",
                "Siliziumtransistor",
                "",
            ),
            t(
                "Switching Transistor",
                "开关晶体管",
                "スイッチング用トランジスタ",
                "Schalttransistor",
                "",
            ),
        ],
    ),
    (
        "diode",
        &[
            t(
                "Surface Mount Rectifier",
                "贴片整流二极管",
                "面実装整流ダイオード",
                "SMD-Gleichrichterdiode",
                "",
            ),
            t(
                "Schottky Barrier Diode",
                "肖特基二极管",
                "ショットキーバリアダイオード",
                "Schottky-Diode",
                "",
            ),
        ],
    ),
    (
        "led",
        &[
            t(
                "Surface Mount LED",
                "贴片发光二极管",
                "チップLED",
                "SMD-Leuchtdiode",
                "",
            ),
            t(
                "Mid-Power LED",
                "中功率LED",
                "中出力LED",
                "LED mittlerer Leistung",
                "",
            ),
        ],
    ),
    (
        "opto",
        &[t(
            "Phototransistor Optocoupler",
            "光电晶体管耦合器",
            "フォトトランジスタカプラ",
            "Optokoppler mit Fototransistor",
            "",
        )],
    ),
    (
        "resistor",
        &[
            t(
                "Thick Film Chip Resistor",
                "厚膜贴片电阻",
                "厚膜チップ抵抗器",
                "Dickschicht-Chipwiderstand",
                "z",
            ),
            t(
                "Thin Film Chip Resistor",
                "薄膜贴片电阻",
                "薄膜チップ抵抗器",
                "Dünnschicht-Chipwiderstand",
                "",
            ),
        ],
    ),
    (
        "capacitor",
        &[
            t(
                "Multilayer Ceramic Capacitor",
                "多层陶瓷电容器",
                "積層セラミックコンデンサ",
                "Keramischer Vielschichtkondensator",
                "j",
            ),
            t(
                "Solid Tantalum Capacitor",
                "固体钽电容器",
                "固体タンタルコンデンサ",
                "Tantal-Elektrolytkondensator",
                "",
            ),
        ],
    ),
    (
        "inductor",
        &[
            t(
                "Chip Ferrite Bead",
                "贴片铁氧体磁珠",
                "チップフェライトビーズ",
                "SMD-Ferritperle",
                "",
            ),
            t(
                "Shielded Power Inductor",
                "屏蔽功率电感",
                "シールド形パワーインダクタ",
                "Geschirmte Speicherdrossel",
                "",
            ),
        ],
    ),
    (
        "crystal",
        &[t(
            "SMD Crystal Unit",
            "贴片石英晶体谐振器",
            "表面実装水晶振動子",
            "SMD-Schwingquarz",
            "j",
        )],
    ),
    (
        "connector",
        &[
            t(
                "Board-to-Wire Connector",
                "线对板连接器",
                "基板対電線用コネクタ",
                "Leiterplattensteckverbinder",
                "",
            ),
            t("Pin Header", "排针", "ピンヘッダ", "Stiftleiste", "d"),
        ],
    ),
    (
        "relay",
        &[
            t(
                "Miniature Power Relay",
                "小型功率继电器",
                "小型パワーリレー",
                "Miniatur-Leistungsrelais",
                "d",
            ),
            t("Signal Relay", "信号继电器", "信号用リレー", "Signalrelais", "d"),
        ],
    ),
    (
        "switch",
        &[
            t(
                "Tactile Switch",
                "轻触开关",
                "タクトスイッチ",
                "Kurzhubtaster",
                "",
            ),
            t(
                "Slide Switch",
                "拨动开关",
                "スライドスイッチ",
                "Schiebeschalter",
                "",
            ),
        ],
    ),
    (
        "module",
        &[
            t(
                "Isolated DC/DC Converter",
                "隔离式DC/DC转换模块",
                "絶縁形DC/DCコンバータ",
                "Isolierter DC/DC-Wandler",
                "",
            ),
            t(
                "Non-Isolated Power Module",
                "非隔离电源模块",
                "非絶縁形電源モジュール",
                "Nicht isoliertes Leistungsmodul",
                "",
            ),
        ],
    ),
];

const FEATURE: [T; 14] = [
    t(
        "Lead-free finish",
        "无铅镀层",
        "鉛フリー端子",
        "Bleifreie Oberfläche",
        "",
    ),
    t(
        "Suitable for reflow soldering",
        "适用于回流焊",
        "リフローはんだ付け対応",
        "Für Reflow-Lötung geeignet",
        "j",
    ),
    t(
        "Tested for every lot",
        "每批次均经过测试",
        "全ロット検査済み",
        "Jede Charge geprüft",
        "",
    ),
    t("Low profile", "低高度设计", "低背形", "Niedrige Bauhöhe", "d"),
    t(
        "Wide temperature range",
        "宽温度范围",
        "広い使用温度範囲",
        "Großer Temperaturbereich",
        "",
    ),
    t(
        "Stable over life",
        "长期稳定性好",
        "長期安定性に優れる",
        "Stabil über die Lebensdauer",
        "",
    ),
    t(
        "Halogen-free materials",
        "无卤材料",
        "ハロゲンフリー材料",
        "Halogenfreie Werkstoffe",
        "",
    ),
    t(
        "High reliability",
        "高可靠性",
        "高信頼性",
        "Hohe Zuverlässigkeit",
        "jd",
    ),
    t(
        "Few external parts",
        "外围元件少",
        "外付け部品が少ない",
        "Wenige externe Bauteile",
        "",
    ),
    t(
        "Space-saving design",
        "节省空间的设计",
        "省スペース設計",
        "Platzsparende Bauform",
        "",
    ),
    t(
        "Automatic placement possible",
        "可自动贴装",
        "自動実装対応",
        "Automatisch bestückbar",
        "",
    ),
    t(
        "Long service life",
        "使用寿命长",
        "長寿命",
        "Lange Lebensdauer",
        "jd",
    ),
    t("Low losses", "低损耗", "低損失", "Geringe Verluste", "j"),
    t(
        "Moisture sensitivity level 1",
        "湿敏等级1级",
        "耐湿レベル1",
        "Feuchteempfindlichkeit Stufe 1",
        "",
    ),
];

const USE: [T; 10] = [
    t("Measuring instruments", "测量仪器", "計測機器", "Messgeräte", "j"),
    t(
        "Industrial controls",
        "工业控制",
        "産業用制御機器",
        "Industriesteuerungen",
        "",
    ),
    t(
        "Household appliances",
        "家用电器",
        "家電製品",
        "Haushaltsgeräte",
        "jd",
    ),
    t("Lighting", "照明", "照明機器", "Beleuchtung", "d"),
    t(
        "Telecom equipment",
        "通信设备",
        "通信機器",
        "Telekommunikation",
        "j",
    ),
    t("Battery chargers", "电池充电器", "充電器", "Ladegeräte", ""),
    t("Audio equipment", "音频设备", "音響機器", "Audiogeräte", ""),
    t(
        "Building automation",
        "楼宇自动化",
        "ビル管理システム",
        "Gebäudeautomation",
        "",
    ),
    t("Motor drives", "电机驱动", "モータ駆動", "Motorantriebe", "z"),
    t("Portable devices", "便携设备", "携帯機器", "Tragbare Geräte", ""),
];

const NOTICE: [T; 6] = [
    t(
        "This document may be changed without notice. The latest issue is valid.",
        "本文件内容如有变更，恕不另行通知，请以最新版本为准。",
        "本資料の内容は予告なく変更することがあります。最新版をご確認ください。",
        "Änderungen dieses Dokuments bleiben vorbehalten. Es gilt die jeweils neueste Ausgabe.",
        "",
    ),
    t(
        "The products are not intended for use in life-supporting equipment.",
        "本产品不适用于生命维持设备。",
        "本製品は生命維持装置への使用を意図していません。",
        "Die Produkte sind nicht für lebenserhaltende Geräte bestimmt.",
        "",
    ),
    t(
        "No licence under any patent is granted by this publication.",
        "本文件的发布不授予任何专利许可。",
        "本資料は特許の実施権を許諾するものではありません。",
        "Mit dieser Veröffentlichung wird keine Lizenz an Schutzrechten erteilt.",
        "",
    ),
    t(
        "Stated values are no guarantee of properties in the legal sense.",
        "所列数值不构成法律意义上的性能保证。",
        "記載値は法的な意味での特性保証ではありません。",
        "Die angegebenen Werte sind keine Zusicherung von Eigenschaften im Rechtssinne.",
        "",
    ),
    t(
        "Liability for damage that follows from improper use is excluded.",
        "对因使用不当造成的损失不承担责任。",
        "不適切な使用による損害について責任を負いません。",
        "Für Schäden durch unsachgemäßen Gebrauch wird keine Haftung übernommen.",
        "",
    ),
    t(
        "Export may need a permit of the authorities.",
        "出口可能需要主管部门的许可。",
        "輸出には当局の許可が必要な場合があります。",
        "Die Ausfuhr kann einer behördlichen Genehmigung bedürfen.",
        "",
    ),
];

const CHANGES: [T; 5] = [
    t("First issue", "首次发布", "初版", "Erste Ausgabe", ""),
    t(
        "Drawing updated",
        "更新图纸",
        "図面更新",
        "Zeichnung aktualisiert",
        "",
    ),
    t(
        "Order codes added",
        "增加订货型号",
        "形名追加",
        "Bestellnummern ergänzt",
        "",
    ),
    t(
        "Limits corrected",
        "修正极限值",
        "定格値修正",
        "Grenzwerte berichtigt",
        "",
    ),
    t(
        "Layout of the document changed",
        "更改文件版式",
        "資料の体裁変更",
        "Layout des Dokuments geändert",
        "",
    ),
];

fn some<'a>(rng: &mut Rng, of: &'a [T], n: usize) -> Vec<&'a T> {
    let mut i: Vec<usize> = (0..of.len()).collect();
    rng.shuffle(&mut i);
    i.into_iter().take(n).map(|i| &of[i]).collect()
}

/// Terms of the tables that were found in no document of their language; the manifest names them.
pub fn unverified() -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (_, t) in TERMS {
        for (mark, lang) in [('z', Lang::Zh), ('j', Lang::Ja), ('d', Lang::De)] {
            if !t.seen.contains(mark) {
                out.entry(lang.name()).or_default().push(t.one(lang, 0));
            }
        }
    }
    out
}

pub fn features(rng: &mut Rng, circuit: bool, mount: Mount, n: usize) -> Vec<&'static T> {
    const SURFACE: [&str; 3] = [
        "Suitable for reflow soldering",
        "Automatic placement possible",
        "Moisture sensitivity level 1",
    ];
    const SOLDERED: [&str; 2] = ["Lead-free finish", "Low losses"];
    let mut v = some(rng, &FEATURE, FEATURE.len());
    v.retain(|t| circuit || t.en != "Few external parts");
    v.retain(|t| mount == Mount::Surface || !SURFACE.contains(&t.en));
    v.retain(|t| mount != Mount::Bare || !SOLDERED.contains(&t.en));
    v.truncate(n);
    v
}
pub fn uses(rng: &mut Rng, n: usize) -> Vec<&'static T> {
    some(rng, &USE, n)
}
pub fn notices(rng: &mut Rng, n: usize) -> Vec<&'static T> {
    some(rng, &NOTICE, n)
}
pub fn changes() -> &'static [T] {
    &CHANGES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_term_has_four_languages_and_known_marks() {
        for (n, t) in TERMS {
            assert!(![t.en, t.zh, t.ja, t.de].contains(&""), "{n}");
            assert!(t.seen.chars().all(|c| "zjd".contains(c)), "{n}");
        }
        assert_eq!(ABS.one(Lang::Ja, 3), "絶対最大定格");
        assert_eq!(ABS.english(1), "Limiting values");
        assert_eq!(ABS.english(5), "Limiting values");
    }
}
