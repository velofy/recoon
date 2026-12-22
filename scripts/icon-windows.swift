// Draws the Windows app icon from assets/mark.svg. Windows icons fill their square, so the tile
// has less space around it than on the Mac, and no shadow.
// usage: swift scripts/icon-windows.swift assets/mark.svg windows/recoon.ico
import AppKit

let mark = NSImage(contentsOfFile: CommandLine.arguments[1])!

func png(_ px: Int) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
                               hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSGraphicsContext.current!.imageInterpolation = .high
    let s = CGFloat(px)
    let edge = px < 32 ? 0 : (s * 0.03).rounded()
    let tile = NSRect(x: edge, y: edge, width: s - 2 * edge, height: s - 2 * edge)
    let shape = NSBezierPath(roundedRect: tile, xRadius: tile.width * 0.22, yRadius: tile.width * 0.22)
    NSGradient(starting: NSColor(srgbRed: 0.20, green: 0.21, blue: 0.24, alpha: 1),
               ending: NSColor(srgbRed: 0.07, green: 0.075, blue: 0.09, alpha: 1))!.draw(in: shape, angle: -90)
    mark.draw(in: tile.insetBy(dx: tile.width * (px < 32 ? 0.08 : 0.14), dy: tile.width * (px < 32 ? 0.08 : 0.14)))
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

func little(_ value: Int, _ bytes: Int) -> [UInt8] { (0..<bytes).map { UInt8(value >> (8 * $0) & 255) } }

let sizes = [16, 20, 24, 32, 40, 48, 64, 80, 96, 128, 256]
let images = sizes.map(png)
var file = Data(little(0, 2) + little(1, 2) + little(sizes.count, 2))
var offset = 6 + 16 * sizes.count
for (size, image) in zip(sizes, images) {
    file.append(contentsOf: [UInt8(size & 255), UInt8(size & 255), 0, 0] + little(1, 2) + little(32, 2)
        + little(image.count, 4) + little(offset, 4))
    offset += image.count
}
images.forEach { file.append($0) }
try! file.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
