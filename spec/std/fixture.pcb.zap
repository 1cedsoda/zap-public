let (x0, y0) = plan.low
let (x1, y1) = plan.high
board_outline(rect(
  x1 - x0 + 2 * margin, y1 - y0 + 2 * margin + 8mm, at: ((x0 + x1) / 2, (y0 + y1) / 2 - 4mm),
), radius: 2mm)
gen {
  for i in 0..plan.needles.len { place(needle[i], at: plan.needles[i].at) }
  for i in 0..plan.guides.len { place(guide[i], at: plan.guides[i].at) }
}
// The header along the lower edge, the feet in the corners.
place(header, at: ((x0 + x1) / 2, y0 - margin - 3mm), rot: 90deg)
place(foot, at: [
  (x0 - margin + 4mm, y0 - margin + 4mm), (x1 + margin - 4mm, y0 - margin + 4mm),
  (x0 - margin + 4mm, y1 + margin - 4mm), (x1 + margin - 4mm, y1 + margin - 4mm),
])
route(all)
