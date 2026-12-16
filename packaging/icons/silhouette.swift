// Turns the rasterized mascot (drawn without its background square) into the
// app icon artwork: fills the holes the background used to show through (the
// raccoon's mask) with the mask color, then crops to the raccoon and centers
// it on a transparent square so it fills the icon.
// Usage: swift silhouette.swift <in.png> <out.png> <margin fraction>
import AppKit

let args = Array(CommandLine.arguments.dropFirst())
guard args.count == 3, let margin = Double(args[2]), margin >= 0, margin < 0.5 else {
    FileHandle.standardError.write("usage: silhouette.swift <in.png> <out.png> <margin fraction>\n".data(using: .utf8)!)
    exit(2)
}
guard let data = FileManager.default.contents(atPath: args[0]),
      let source = NSBitmapImageRep(data: data) else {
    FileHandle.standardError.write("cannot load \(args[0])\n".data(using: .utf8)!)
    exit(1)
}

// Mask color: the background color of assets/mascot/osdy-code-mapache-ambar.svg.
let mask: [Double] = [0x15, 0x16, 0x2A]
let width = source.pixelsWide
let height = source.pixelsHigh

// Redraw into the same kind of bitmap render.swift writes (device RGB,
// premultiplied RGBA, 8 bits), so the bytes below have a known layout and
// the colors are not converted on the way.
func bitmap(_ w: Int, _ h: Int) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: w * 4, bitsPerPixel: 32)!
    rep.size = NSSize(width: w, height: h)
    return rep
}
func drawing(into rep: NSBitmapImageRep, _ body: () -> Void) {
    NSGraphicsContext.saveGraphicsState()
    let context = NSGraphicsContext(bitmapImageRep: rep)!
    context.imageInterpolation = .high
    NSGraphicsContext.current = context
    body()
    NSGraphicsContext.restoreGraphicsState()
}
let filled = bitmap(width, height)
drawing(into: filled) { source.draw(in: NSRect(x: 0, y: 0, width: width, height: height)) }
let pixels = filled.bitmapData!

// Flood fill the outside from the border through pixels that are not solid.
// Whatever not-solid pixel the fill cannot reach is enclosed by the raccoon.
let solid: UInt8 = 128
var outside = [Bool](repeating: false, count: width * height)
var stack: [Int] = []
for x in 0..<width { stack.append(x); stack.append((height - 1) * width + x) }
for y in 0..<height { stack.append(y * width); stack.append(y * width + width - 1) }
while let p = stack.popLast() {
    if outside[p] || pixels[p * 4 + 3] >= solid { continue }
    outside[p] = true
    let x = p % width, y = p / width
    if x > 0 { stack.append(p - 1) }
    if x < width - 1 { stack.append(p + 1) }
    if y > 0 { stack.append(p - width) }
    if y < height - 1 { stack.append(p + width) }
}

// Put enclosed pixels over the mask color (premultiplied "over"), and
// measure the raccoon.
var minX = width, minY = height, maxX = -1, maxY = -1
for p in 0..<(width * height) {
    let i = p * 4
    if !outside[p] && pixels[i + 3] < 255 {
        let rest = 1 - Double(pixels[i + 3]) / 255
        for c in 0..<3 {
            pixels[i + c] = UInt8(min(255, (Double(pixels[i + c]) + mask[c] * rest).rounded()))
        }
        pixels[i + 3] = 255
    }
    if pixels[i + 3] > 5 {
        let x = p % width, y = p / width
        minX = min(minX, x); maxX = max(maxX, x)
        minY = min(minY, y); maxY = max(maxY, y)
    }
}
guard maxX >= minX else {
    FileHandle.standardError.write("\(args[0]) is empty\n".data(using: .utf8)!)
    exit(1)
}

// Center the raccoon's bounding box on a square canvas of the same size.
let side = width
let box = Double(max(maxX - minX + 1, maxY - minY + 1))
let scale = Double(side) * (1 - 2 * margin) / box
let drawnW = Double(maxX - minX + 1) * scale
let drawnH = Double(maxY - minY + 1) * scale
let out = bitmap(side, side)
let image = NSImage(size: NSSize(width: width, height: height))
image.addRepresentation(filled)
// AppKit's origin is bottom-left; bitmap rows are top-down.
let crop = NSRect(x: minX, y: height - 1 - maxY, width: maxX - minX + 1, height: maxY - minY + 1)
let target = NSRect(x: (Double(side) - drawnW) / 2, y: (Double(side) - drawnH) / 2,
                    width: drawnW, height: drawnH)
drawing(into: out) { image.draw(in: target, from: crop, operation: .copy, fraction: 1) }
guard let png = out.representation(using: .png, properties: [:]) else {
    FileHandle.standardError.write("cannot encode \(args[1])\n".data(using: .utf8)!)
    exit(1)
}
try png.write(to: URL(fileURLWithPath: args[1]))
