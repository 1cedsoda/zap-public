//! Sentences that say little, as the running text of a sheet does. They are our own, in four languages, and no native
//! speaker has read them. A sentence about resets has no place in the sheet of a pin header, so there are three kinds.

use super::tables::Mount;
use super::words::T;
use crate::rng::Rng;

const fn s(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}

const ANY: [T; 14] = [
    s(
        "The part is made for automatic assembly and holds its values over the whole temperature range.",
        "该产品适用于自动装配，在整个温度范围内性能稳定。",
        "本製品は自動実装に適し、全温度範囲で安定した特性を保ちます。",
        "Das Bauteil ist für die automatische Bestückung ausgelegt und hält seine Werte über den gesamten Temperaturbereich.",
    ),
    s(
        "Values in the curves are typical and are not tested in production.",
        "曲线中的数值为典型值，生产中不做测试。",
        "グラフの値は代表値であり、量産時の検査対象ではありません。",
        "Die Werte der Kennlinien sind typisch und werden in der Fertigung nicht geprüft.",
    ),
    s(
        "The user has to check whether the part suits the intended application.",
        "用户须自行确认产品是否适合其应用。",
        "使用用途への適合性はお客様にてご確認ください。",
        "Der Anwender hat zu prüfen, ob das Bauteil für den vorgesehenen Einsatz geeignet ist.",
    ),
    s(
        "Avoid mechanical stress on the terminals during assembly.",
        "装配过程中应避免对端子施加机械应力。",
        "実装時に端子へ機械的な力を加えないでください。",
        "Mechanische Belastung der Anschlüsse beim Einbau ist zu vermeiden.",
    ),
    s(
        "At higher temperatures the load has to be reduced according to the derating curve.",
        "温度较高时，应按降额曲线减小负荷。",
        "高温時は負荷軽減曲線に従って負荷を減らしてください。",
        "Bei höheren Temperaturen ist die Belastung gemäß der Lastminderungskurve zu verringern.",
    ),
    s(
        "Store the parts in the original packing and in a dry place.",
        "请将产品置于原包装内并存放在干燥处。",
        "製品は元の包装のまま乾燥した場所に保管してください。",
        "Die Bauteile sind in der Originalverpackung und trocken zu lagern.",
    ),
    s(
        "Do not clean the part with ultrasound.",
        "请勿使用超声波清洗。",
        "超音波洗浄は行わないでください。",
        "Das Bauteil darf nicht mit Ultraschall gereinigt werden.",
    ),
    s(
        "Unless noted otherwise, all values were measured at room temperature.",
        "除非另有说明，所有数值均在室温下测得。",
        "特に指定のない限り、値はすべて室温で測定したものです。",
        "Sofern nicht anders angegeben, wurden alle Werte bei Raumtemperatur gemessen.",
    ),
    s(
        "Parts from an opened bag should be used up soon.",
        "开封后的产品应尽快使用完毕。",
        "開封後の製品は早めにご使用ください。",
        "Bauteile aus einem geöffneten Beutel sollten zügig verarbeitet werden.",
    ),
    s(
        "Repair with a soldering iron is allowed once per terminal.",
        "每个端子只允许用烙铁返修一次。",
        "はんだごてによる修正は端子ごとに一回までとします。",
        "Eine Nacharbeit mit dem Lötkolben ist je Anschluss einmal zulässig.",
    ),
    s(
        "Samples and further test reports are available on request.",
        "可按要求提供样品及其他测试报告。",
        "サンプルおよび詳細な試験報告書はご要望に応じて提供します。",
        "Muster und weitere Prüfberichte sind auf Anfrage erhältlich.",
    ),
    s(
        "The colour of the body may differ between lots without any effect on the function.",
        "不同批次的外壳颜色可能略有差异，不影响功能。",
        "外装の色は製造ロットにより異なる場合がありますが、機能に影響はありません。",
        "Die Farbe des Gehäuses kann je nach Charge abweichen, ohne dass dies die Funktion berührt.",
    ),
    s(
        "Several limits must not be reached at the same time.",
        "不得同时达到多项极限值。",
        "複数の定格値に同時に達しないようにしてください。",
        "Mehrere Grenzwerte dürfen nicht gleichzeitig erreicht werden.",
    ),
    s(
        "Corrosive gases and condensation have to be kept away from the assembled board.",
        "应避免装配后的电路板接触腐蚀性气体和冷凝水。",
        "実装後の基板は腐食性ガスや結露を避けてください。",
        "Aggressive Gase und Betauung sind von der bestückten Leiterplatte fernzuhalten.",
    ),
];

const CIRCUIT: [T; 14] = [
    s(
        "Keep the connections short and place the bypass capacitor close to the supply pin.",
        "连接线应尽量短，旁路电容应靠近电源引脚放置。",
        "配線は短くし、バイパスコンデンサは電源端子の近くに配置してください。",
        "Die Verbindungen sind kurz zu halten und der Stützkondensator ist nahe am Versorgungsanschluss zu platzieren.",
    ),
    s(
        "The protection circuit switches the output off when the limit is exceeded and restarts by itself.",
        "超过限值时，保护电路关断输出并自动重新启动。",
        "制限値を超えると保護回路が出力を遮断し、自動的に再起動します。",
        "Die Schutzschaltung schaltet den Ausgang beim Überschreiten des Grenzwerts ab und startet selbsttätig neu.",
    ),
    s(
        "Unused inputs must not be left open.",
        "未使用的输入端不得悬空。",
        "未使用の入力端子は開放しないでください。",
        "Unbenutzte Eingänge dürfen nicht offen bleiben.",
    ),
    s(
        "The internal reference is trimmed during production.",
        "内部基准在生产过程中经过修调。",
        "内部基準電圧は製造時に調整されています。",
        "Die interne Referenz wird während der Fertigung abgeglichen.",
    ),
    s(
        "The figure shows a circuit with the smallest number of external parts.",
        "图中所示电路使用的外围元件最少。",
        "図は外付け部品を最小限にした回路例です。",
        "Das Bild zeigt eine Schaltung mit der kleinsten Zahl externer Bauteile.",
    ),
    s(
        "A wide copper area under the part improves the heat flow.",
        "器件下方较大的铜箔面积有利于散热。",
        "部品下の銅箔面積を広くすると放熱性が向上します。",
        "Eine große Kupferfläche unter dem Bauteil verbessert die Wärmeabfuhr.",
    ),
    s(
        "The timing starts with the falling edge of the select signal.",
        "时序从选择信号的下降沿开始。",
        "タイミングは選択信号の立ち下がりから始まります。",
        "Der Ablauf beginnt mit der fallenden Flanke des Auswahlsignals.",
    ),
    s(
        "All settings return to their defaults after a reset.",
        "复位后所有设置恢复为默认值。",
        "リセット後、すべての設定は初期値に戻ります。",
        "Nach einem Reset gelten wieder alle Voreinstellungen.",
    ),
    s(
        "The supply has to rise steadily while the circuit starts.",
        "启动期间电源电压应单调上升。",
        "起動時の電源電圧は単調に立ち上げてください。",
        "Die Versorgungsspannung muss während des Anlaufs stetig ansteigen.",
    ),
    s(
        "A larger output capacitor lowers the ripple but lengthens the start.",
        "增大输出电容可降低纹波，但会延长启动时间。",
        "出力コンデンサを大きくするとリップルは減りますが、起動時間は長くなります。",
        "Ein größerer Ausgangskondensator senkt die Welligkeit, verlängert aber den Anlauf.",
    ),
    s(
        "Signal and power ground meet at a single point of the board.",
        "信号地与功率地应在电路板上单点连接。",
        "信号グランドと電源グランドは基板上の一点で接続してください。",
        "Signal- und Leistungsmasse werden an einem einzigen Punkt der Leiterplatte verbunden.",
    ),
    s(
        "The outputs stay in the high-impedance state until the supply is stable.",
        "电源稳定之前，输出保持高阻态。",
        "電源が安定するまで出力はハイインピーダンス状態を保ちます。",
        "Die Ausgänge bleiben hochohmig, bis die Versorgung stabil ist.",
    ),
    s(
        "A series resistor limits the current when the input is driven above the supply.",
        "当输入电压高于电源时，可用串联电阻限制电流。",
        "入力が電源電圧を超える場合は直列抵抗で電流を制限してください。",
        "Ein Vorwiderstand begrenzt den Strom, wenn der Eingang über die Versorgung hinaus angesteuert wird.",
    ),
    s(
        "Fast edges call for a closed ground plane below the traces.",
        "对于快速边沿，走线下方应有完整的地平面。",
        "高速信号では配線の下に連続したグランド層が必要です。",
        "Steile Flanken verlangen eine geschlossene Massefläche unter den Leiterbahnen.",
    ),
];

const SIMPLE: [T; 6] = [
    s(
        "The coating protects the element against humidity.",
        "涂层可保护元件免受潮湿影响。",
        "保護膜により素子は湿気から守られます。",
        "Die Beschichtung schützt das Element vor Feuchtigkeit.",
    ),
    s(
        "The surface of the terminals is tin over nickel.",
        "端子表面为镍底镀锡。",
        "端子表面はニッケル下地の錫めっきです。",
        "Die Anschlüsse sind über einer Nickelschicht verzinnt.",
    ),
    s(
        "Other values and sizes can be made to order.",
        "可按订单生产其他数值和尺寸。",
        "その他の値や寸法も受注生産が可能です。",
        "Andere Werte und Abmessungen werden auf Bestellung gefertigt.",
    ),
    s(
        "Do not bend the board near the part after soldering.",
        "焊接后请勿在元件附近弯曲电路板。",
        "はんだ付け後は部品の近くで基板を曲げないでください。",
        "Nach dem Löten darf die Leiterplatte in der Nähe des Bauteils nicht gebogen werden.",
    ),
    s(
        "Flux residue has to be removed when the part is used at high humidity.",
        "在高湿环境中使用时，应清除助焊剂残留物。",
        "高湿度の環境で使用する場合はフラックス残渣を除去してください。",
        "Bei Einsatz in hoher Luftfeuchte sind Flussmittelreste zu entfernen.",
    ),
    s(
        "The measurement starts one hour after conditioning.",
        "预处理一小时后开始测量。",
        "測定は前処理の一時間後に開始します。",
        "Die Messung beginnt eine Stunde nach der Vorbehandlung.",
    ),
];

/// Beginnings of the sentences that hold only for parts from a reel, and for parts that are soldered.
const SURFACE: [&str; 3] = [
    "The part is made for automatic",
    "Parts from an opened bag",
    "Do not bend the board",
];
const SOLDERED: [&str; 10] = [
    "Values in the curves",
    "Avoid mechanical stress on the terminals",
    "At higher temperatures",
    "Do not clean the part",
    "Repair with a soldering iron",
    "Several limits",
    "Corrosive gases",
    "The coating protects the element",
    "The surface of the terminals",
    "Flux residue",
];
/// `n` sentences, none twice. `circuit` tells a chip or module from a plain component.
pub fn some(rng: &mut Rng, circuit: bool, mount: Mount, n: usize) -> Vec<&'static T> {
    let own: &[T] = if circuit { &CIRCUIT } else { &SIMPLE };
    let begins = |t: &T, of: &[&str]| of.iter().any(|s| t.en.starts_with(s));
    let mut all: Vec<&T> = ANY.iter().chain(own).collect();
    all.retain(|t| mount == Mount::Surface || !begins(t, &SURFACE));
    all.retain(|t| mount != Mount::Bare || !begins(t, &SOLDERED));
    rng.shuffle(&mut all);
    all.truncate(n);
    all
}

/// Chapters of running text.
pub const TOPICS: [T; 12] = [
    s("Handling", "使用注意事项", "取り扱い上の注意", "Handhabung"),
    s("Storage", "储存", "保管", "Lagerung"),
    s("Mounting", "安装", "実装", "Montage"),
    s("Board design", "电路板设计", "基板設計", "Leiterplattenentwurf"),
    s("Thermal design", "热设计", "放熱設計", "Wärmeauslegung"),
    s("Cleaning", "清洗", "洗浄", "Reinigung"),
    s("Measurement", "测量方法", "測定方法", "Messverfahren"),
    s("Inspection", "检验", "検査", "Prüfung"),
    s("Derating", "降额", "負荷軽減", "Lastminderung"),
    s("Quality", "质量保证", "品質保証", "Qualitätssicherung"),
    s("Environment", "环境保护", "環境対応", "Umweltschutz"),
    s("Repair", "返修", "リワーク", "Nacharbeit"),
];
