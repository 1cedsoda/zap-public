// What the tables and templates say, in the languages of the editor.
#let words = (
  en: (
    qty: "Qty", designators: "Designators", mpn: "Part number", manufacturer: "Manufacturer", value: "Value",
    package: "Package", component: "Component", footprint: "Footprint", distributor: "Distributor", sku: "Order code",
    net: "Net", pins: "Pins", count: "Pins", meanings: "Meaning", layer: "Layer", kind: "Kind", material: "Material",
    thickness: "Thickness", severity: "Severity", code: "Code", message: "Finding", place: "Source",
    unit-price: "Unit price", price: "Price", ordered: "Order", total: "Total for {} boards", x: "X (mm)", y: "Y (mm)",
    rotation: "Rotation", side: "Side", top: "Top", bottom: "Bottom", project: "Project", "context": "Context",
    date: "Date", size: "Board size", parts: "Parts", nets: "Nets", copper-layers: "Copper layers",
    contents: "Contents", page: "Page {} of {}", no-picture: "No 3D picture: the machine that exported the data has no graphics adapter.",
    nothing: "None.", copper: "Copper", mask: "Solder mask", paste: "Solder paste", silk: "Silkscreen", fab: "Fabrication",
    courtyard: "Courtyard", dielectric: "Dielectric", error: "Error", warning: "Warning", info: "Info", hint: "Hint",
    revision: "Revision", title: "Title", sheet: "Sheet", scale: "Scale", role: "Role", approved: "Approved by",
    module: "Module", size-of-paper: "Paper", no-sheet: "On no sheet: {}", part-of: "{}, {} of {}", places: "Where it is",
    total-thickness: "Finished board: {} mm", symbol: "Symbol", size-of-hole: "Hole", plating: "Wall", holes: "Count",
    plated: "plated", not-plated: "not plated", all-holes: "{} holes, {} tools", path: "Path", fabricator: "Process",
    goes-on: "→ 3/B4: the net goes on on sheet 3 in zone B4.", cross-references: "Nets on several sheets",
  ),
  zh: (
    qty: "数量", designators: "位号", mpn: "型号", manufacturer: "制造商", value: "值",
    package: "封装", component: "元件", footprint: "焊盘图形", distributor: "分销商", sku: "订货号",
    net: "网络", pins: "引脚", count: "引脚数", meanings: "含义", layer: "层", kind: "类型", material: "材料",
    thickness: "厚度", severity: "级别", code: "代码", message: "问题", place: "源代码",
    unit-price: "单价", price: "价格", ordered: "订购", total: "{} 块板合计", x: "X (mm)", y: "Y (mm)",
    rotation: "旋转", side: "面", top: "顶面", bottom: "底面", project: "项目", "context": "上下文",
    date: "日期", size: "板尺寸", parts: "元件数", nets: "网络数", copper-layers: "铜层数",
    contents: "目录", page: "第 {} 页，共 {} 页", no-picture: "没有三维图片：导出数据的计算机没有图形适配器。",
    nothing: "无。", copper: "铜", mask: "阻焊", paste: "锡膏", silk: "丝印", fab: "制造",
    courtyard: "占位区", dielectric: "介质", error: "错误", warning: "警告", info: "信息", hint: "提示",
    revision: "版本", title: "标题", sheet: "图纸", scale: "比例", role: "职责", approved: "批准",
    module: "模块", size-of-paper: "纸张", no-sheet: "不在任何图纸上：{}", part-of: "{}，{}/{}", places: "位置",
    total-thickness: "成品板厚：{} mm", symbol: "符号", size-of-hole: "孔", plating: "孔壁", holes: "数量",
    plated: "金属化", not-plated: "非金属化", all-holes: "{} 个孔，{} 种钻头", path: "路径", fabricator: "工艺",
    goes-on: "→ 3/B4：网络在第 3 张图纸的 B4 区继续。", cross-references: "跨图纸的网络",
  ),
)

// The word `key` in `lang`; by default in the language of the text around it. Needs context.
#let word(key, lang: auto) = {
  let lang = if lang == auto { text.lang } else { lang }
  words.at(lang, default: words.en).at(key, default: key)
}

#let fill(sentence, ..values) = {
  let parts = sentence.split("{}")
  let values = values.pos().map(str)
  parts.enumerate().map(((i, part)) => part + values.at(i, default: "")).join()
}
