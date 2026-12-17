// Puts the transparent icon artwork on a rounded-square plate for macOS.
// Since macOS 26 the system shrinks any app icon that does not fill the
// rounded square and puts it on a gray plate of its own; this draws the plate
// ourselves, on Apple's macOS icon grid (an 824 px plate centered on a
// 1024 px canvas, corner radius 185.4 px), in the mascot's background color.
// Usage: swift plate.swift <in.png> <out.png> <artwork fraction of the plate>
import AppKit

let args = Array(CommandLine.arguments.dropFirst())
guard args.count == 3, let fraction = Double(args[2]), fraction > 0, fraction <= 1 else {
    FileHandle.standardError.write("usage: plate.swift <in.png> <out.png> <artwork fraction>\n".data(using: .utf8)!)
    exit(2)
}
guard let artwork = NSImage(contentsOfFile: args[0]) else {
    FileHandle.standardError.write("cannot load \(args[0])\n".data(using: .utf8)!)
    exit(1)
}

let side = 1024.0
let plateSide = 824.0
let radius = 185.4
// The background color of assets/mascot/osdy-code-mapache-ambar.svg.
let color = NSColor(deviceRed: 0x15 / 255.0, green: 0x16 / 255.0, blue: 0x2A / 255.0, alpha: 1)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(side), pixelsHigh: Int(side),
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
rep.size = NSSize(width: side, height: side)
NSGraphicsContext.saveGraphicsState()
let context = NSGraphicsContext(bitmapImageRep: rep)!
context.imageInterpolation = .high
NSGraphicsContext.current = context
let inset = (side - plateSide) / 2
let plate = NSRect(x: inset, y: inset, width: plateSide, height: plateSide)
color.setFill()
NSBezierPath(roundedRect: plate, xRadius: radius, yRadius: radius).fill()
let artSide = plateSide * fraction
let artInset = (side - artSide) / 2
artwork.draw(in: NSRect(x: artInset, y: artInset, width: artSide, height: artSide))
NSGraphicsContext.restoreGraphicsState()
guard let png = rep.representation(using: .png, properties: [:]) else {
    FileHandle.standardError.write("cannot encode \(args[1])\n".data(using: .utf8)!)
    exit(1)
}
try png.write(to: URL(fileURLWithPath: args[1]))
