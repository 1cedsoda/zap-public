board_outline(match plan.outline {
  Some(o) => o,
  None => rect(plan.width, plan.height, at: (plan.width / 2, plan.height / 2)),
})
gen {
  for k in keys(plan.boards) { place(board[k], at: plan.boards[k].at, rot: plan.boards[k].turn) }
  for k in keys(marks) {
    place(fiducial_top[k], at: marks[k])
    place(fiducial_bottom[k], at: marks[k], side: bottom)
  }
  for k in keys(holes) { place(tooling[k], at: holes[k]) }
  for k in keys(plan.tabs) {
    place(bites[k], at: plan.tabs[k].at, rot: plan.tabs[k].turn)
  }
  }
  let tab_line: {keys(plan.tabs): BreakLine} = break_line(from: plan.tabs[index].from, to: plan.tabs[index].to, by: tab)
  let score_line: {keys(plan.scores): BreakLine} = break_line(from: plan.scores[index].from, to: plan.scores[index].to, by: score)
