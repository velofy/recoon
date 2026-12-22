// Draws the app icon and the menu bar glyph from assets/mark.svg.
// usage: swift scripts/icons.swift <mark.svg> <output folder>
import AppKit

let mark = NSImage(contentsOfFile: CommandLine.arguments[1])!
let out = CommandLine.arguments[2]

func png(_ px: Int, _ path: String, _ draw: (CGFloat) -> Void) {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
                               hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSGraphicsContext.current!.imageInterpolation = .high
    draw(CGFloat(px))
    NSGraphicsContext.restoreGraphicsState()
    try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
}

func icon(_ s: CGFloat) {
    let tile = NSRect(x: s * 0.0977, y: s * 0.0977, width: s * 0.8046, height: s * 0.8046)
    let shape = NSBezierPath(roundedRect: tile, xRadius: s * 0.181, yRadius: s * 0.181)
    NSGraphicsContext.current!.cgContext.setShadow(offset: CGSize(width: 0, height: -s * 0.01), blur: s * 0.02,
                                                   color: NSColor.black.withAlphaComponent(0.3).cgColor)
    NSColor.black.setFill()
    shape.fill()
    NSGraphicsContext.current!.cgContext.setShadow(offset: .zero, blur: 0, color: nil)
    NSGradient(starting: NSColor(srgbRed: 0.20, green: 0.21, blue: 0.24, alpha: 1),
               ending: NSColor(srgbRed: 0.07, green: 0.075, blue: 0.09, alpha: 1))!.draw(in: shape, angle: -90)
    mark.draw(in: tile.insetBy(dx: s * 0.12, dy: s * 0.12))
}

let set = out + "/Recoon.iconset"
try! FileManager.default.createDirectory(atPath: set, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    png(size, "\(set)/icon_\(size)x\(size).png", icon)
    png(size * 2, "\(set)/icon_\(size)x\(size)@2x.png", icon)
}

// One colour for the menu bar: the same glyph, with the webcam rectangle left open.
png(54, out + "/MenuBar.png") { s in
    mark.draw(in: NSRect(x: 0, y: 0, width: s, height: s))
    NSGraphicsContext.current!.compositingOperation = .destinationOut
    NSRect(x: 0.13 * s, y: 0.31 * s, width: 0.25 * s, height: 0.18 * s).fill()
    NSGraphicsContext.current!.compositingOperation = .sourceIn
    NSColor.black.setFill()
    NSRect(x: 0, y: 0, width: s, height: s).fill()
}
