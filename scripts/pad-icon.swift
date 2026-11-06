import AppKit

let arguments = CommandLine.arguments
guard arguments.count == 5,
      let source = NSImage(contentsOfFile: arguments[1]),
      let artwork = Double(arguments[3]),
      let canvas = Double(arguments[4]) else {
  FileHandle.standardError.write(Data("usage: pad-icon <input> <output> <artwork> <canvas>\n".utf8))
  exit(2)
}

let side = Int(canvas)
guard let bitmap = NSBitmapImageRep(
  bitmapDataPlanes: nil,
  pixelsWide: side,
  pixelsHigh: side,
  bitsPerSample: 8,
  samplesPerPixel: 4,
  hasAlpha: true,
  isPlanar: false,
  colorSpaceName: .deviceRGB,
  bytesPerRow: 0,
  bitsPerPixel: 0),
      let context = NSGraphicsContext(bitmapImageRep: bitmap) else { exit(1) }

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = context

// Legacy macOS icons carry their own ambient shadow; the caller's source has none.
let shadow = NSShadow()
shadow.shadowColor = NSColor.black.withAlphaComponent(0.38)
shadow.shadowBlurRadius = canvas / 64
shadow.shadowOffset = NSSize(width: 0, height: -(canvas / 100))
shadow.set()

let offset = (canvas - artwork) / 2
source.draw(
  in: NSRect(x: offset, y: offset, width: artwork, height: artwork),
  from: .zero,
  operation: .sourceOver,
  fraction: 1)
NSGraphicsContext.restoreGraphicsState()

guard let encoded = bitmap.representation(using: .png, properties: [:]) else { exit(1) }
try encoded.write(to: URL(fileURLWithPath: arguments[2]))
