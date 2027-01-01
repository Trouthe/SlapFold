// Looks at the screen and uses the mouse, for the update test.
//   hand window PID      where the window is: x y width height
//   hand front           whose window is in front: a process number
//   hand click X Y
//   hand blue X Y        succeeds when that spot has the colour of the main buttons
//   hand drawn X Y       succeeds when there is a picture around that spot, and not just one colour
import AppKit

let a = CommandLine.arguments

func look(_ x: Int, _ y: Int, _ size: Int) -> NSBitmapImageRep {
  let f = NSTemporaryDirectory() + "spot.png", p = Process()
  p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
  p.arguments = ["-x", "-R", "\(x),\(y),\(size),\(size)", f]
  try! p.run(); p.waitUntilExit()
  guard let d = FileManager.default.contents(atPath: f), let b = NSBitmapImageRep(data: d) else { exit(2) }
  return b
}

switch a[1] {
case "window":
  for w in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
  where w["kCGWindowOwnerPID"] as? Int == Int(a[2]) && w["kCGWindowLayer"] as? Int == 0 {
    let b = w["kCGWindowBounds"] as! [String: Double]
    print(Int(b["X"]!), Int(b["Y"]!), Int(b["Width"]!), Int(b["Height"]!))
    exit(0)
  }
  exit(1)
case "front":
  print(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0)
case "click":
  let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
  for t: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
    CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
    usleep(120_000)
  }
  CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: 5, y: 400), mouseButton: .left)!.post(tap: .cghidEventTap)
  usleep(50_000)
case "blue":
  let c = look(Int(a[2])!, Int(a[3])!, 2).colorAt(x: 0, y: 0)!
  exit(c.blueComponent > 0.75 && c.redComponent < 0.4 ? 0 : 1)
case "drawn":
  let b = look(Int(a[2])! - 100, Int(a[3])! - 100, 200)
  let spots = (0..<400).map { b.colorAt(x: $0 % 20 * 10 * b.pixelsWide / 200, y: $0 / 20 * 10 * b.pixelsHigh / 200)! }
  exit(spots.contains { abs($0.redComponent - spots[0].redComponent) > 0.2 } ? 0 : 1)
default: exit(2)
}
