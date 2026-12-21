// Run from the repository root: swift scripts/macos-icon.swift [--generate | --repair | --catalog] [icon.icns]
import AppKit
import Carbon

struct IconError: Error, CustomStringConvertible {
    let description: String
    init(_ message: String) { description = message }
}

struct Entry {
    let type: String
    let body: Data
}

func readEntries(_ data: Data) throws -> [Entry] {
    func uint32(_ offset: Int) -> Int {
        data[offset..<offset + 4].reduce(0) { ($0 << 8) | Int($1) }
    }
    guard data.count >= 8, data.prefix(4) == Data("icns".utf8), uint32(4) == data.count else {
        throw IconError("Invalid ICNS header")
    }
    var entries: [Entry] = []
    var offset = 8
    while offset < data.count {
        guard offset + 8 <= data.count else { throw IconError("Truncated ICNS entry") }
        let length = uint32(offset + 4)
        guard length >= 8, offset + length <= data.count else {
            throw IconError("Invalid ICNS entry length")
        }
        entries.append(Entry(
            type: String(decoding: data[offset..<offset + 4], as: UTF8.self),
            body: data.subdata(in: offset + 8..<offset + length)
        ))
        offset += length
    }
    return entries
}

func chunk(_ type: String, _ body: Data) -> Data {
    var length = UInt32(body.count + 8).bigEndian
    return Data(type.utf8) + withUnsafeBytes(of: &length) { Data($0) } + body
}

func buildCatalog(_ entries: [Entry], beside path: URL) throws {
    let fm = FileManager.default
    let directory = fm.temporaryDirectory.appendingPathComponent("beckwell-assets-\(UUID().uuidString)")
    let catalog = directory.appendingPathComponent("Icons.xcassets")
    let icons = catalog.appendingPathComponent("Beckwell.appiconset")
    let output = directory.appendingPathComponent("output")
    try fm.createDirectory(at: icons, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: directory) }
    try fm.createDirectory(at: output, withIntermediateDirectories: true)
    let info: [String: Any] = ["author": "xcode", "version": 1]
    try JSONSerialization.data(withJSONObject: ["info": info]).write(to: catalog.appendingPathComponent("Contents.json"))
    let slots: [(Int, Int, String?)] = [
        (16, 1, nil), (16, 2, "ic11"), (32, 1, nil), (32, 2, "ic12"),
        (128, 1, "ic07"), (128, 2, "ic13"), (256, 1, "ic08"), (256, 2, "ic14"),
        (512, 1, "ic09"), (512, 2, "ic10")
    ]
    var images: [[String: String]] = []
    for (size, scale, slot) in slots {
        let data: Data
        if let slot {
            guard let entry = entries.first(where: { $0.type == slot }) else {
                throw IconError("Missing catalog source: \(slot)")
            }
            data = entry.body
        } else {
            data = try reference(size)
        }
        let filename = "icon-\(size)-\(scale).png"
        try data.write(to: icons.appendingPathComponent(filename))
        images.append(["idiom": "mac", "size": "\(size)x\(size)", "scale": "\(scale)x", "filename": filename])
    }
    try JSONSerialization.data(withJSONObject: ["info": info, "images": images], options: .prettyPrinted)
        .write(to: icons.appendingPathComponent("Contents.json"))
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
    process.arguments = ["actool", catalog.path, "--compile", output.path, "--platform", "macosx",
                         "--minimum-deployment-target", "10.13", "--app-icon", "Beckwell",
                         "--output-partial-info-plist", directory.appendingPathComponent("Info.plist").path]
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { throw IconError("actool failed: \(process.terminationStatus)") }
    // Do not use actool's ICNS; keep the existing ICNS, which has the largest size first.
    let destination = path.deletingLastPathComponent().appendingPathComponent("Assets.car")
    try Data(contentsOf: output.appendingPathComponent("Assets.car")).write(to: destination, options: .atomic)
    print("Generated \(destination.path)")
}

// Inspect the PNG metadata independently of AppKit. AppKit-to-AppKit pixel
// comparisons can miss gAMA=2.2, which other decoders display too brightly.
func validatePNGColorSpace(_ data: Data, name: String) throws {
    guard data.prefix(8) == Data([137, 80, 78, 71, 13, 10, 26, 10]) else {
        throw IconError("Expected PNG: \(name)")
    }
    var offset = 8
    var srgb = false
    while offset < data.count {
        guard data.count - offset >= 12 else { throw IconError("Truncated PNG: \(name)") }
        let length = data[offset..<offset + 4].reduce(0) { ($0 << 8) | Int($1) }
        guard length <= data.count - offset - 12 else { throw IconError("Truncated PNG chunk: \(name)") }
        let type = String(decoding: data[offset + 4..<offset + 8], as: UTF8.self)
        let payload = data.subdata(in: offset + 8..<offset + 8 + length)
        if type == "sRGB" {
            guard length == 1, payload[0] <= 3 else { throw IconError("Invalid sRGB chunk: \(name)") }
            srgb = true
        } else if type == "gAMA" {
            guard payload == Data([0, 0, 177, 143]) else {
                throw IconError("Conflicting PNG gamma; export sRGB (gAMA 45455), not display gamma 2.2: \(name)")
            }
        } else if type == "iCCP" {
            throw IconError("Convert artwork to sRGB before export; do not mix ICC and sRGB tags: \(name)")
        }
        offset += length + 12
    }
    guard srgb else { throw IconError("Missing explicit sRGB PNG tag: \(name)") }
}

func reference(_ size: Int) throws -> Data {
    try Data(contentsOf: URL(fileURLWithPath: "resources/app-icons/icon-\(size).png"))
}

func generateArtwork() throws -> [Entry] {
    // The source images are fixed, so repeated runs do not accumulate scaling up or down.
    let source = NSBitmapImageRep(data: try Data(contentsOf: URL(fileURLWithPath: "resources/app-icons/mac-source.png")))!
    let master = NSImage(cgImage: source.cgImage!, size: NSSize(width: 1024, height: 1024))
    let glyphSource = NSBitmapImageRep(data: try Data(contentsOf: URL(fileURLWithPath: "resources/app-icons/small-glyph.png")))!
    let glyphSize = CGSize(width: glyphSource.pixelsWide, height: glyphSource.pixelsHigh)
    let glyph = NSImage(cgImage: glyphSource.cgImage!, size: glyphSize)
    func artwork(_ size: Int, small: Bool) throws -> Data {
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: size * 4, bitsPerPixel: 32)!
        bitmap.bitmapData!.initialize(repeating: 0, count: bitmap.bytesPerRow * size)
        if small {
            // Keep the outline of small sizes and adjust the glyph's margin only inside the background color.
            let outline = NSBitmapImageRep(data: try Data(contentsOf: URL(fileURLWithPath:
                "resources/app-icons/small-background-\(size).png")))!
            for y in 0..<size { for x in 0..<size {
                bitmap.setColor(NSColor(deviceRed: 255.0 / 255, green: 201.0 / 255, blue: 77.0 / 255,
                    alpha: outline.colorAt(x: x, y: y)!.alphaComponent), atX: x, y: y)
            }}
        }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        NSGraphicsContext.current!.imageInterpolation = .high
        let scale = Double(size) * 0.80 / max(glyphSize.width, glyphSize.height)
        let width = small ? glyphSize.width * scale : Double(size)
        let height = small ? glyphSize.height * scale : Double(size)
        (small ? glyph : master).draw(
            in: NSRect(x: (Double(size) - width) / 2, y: (Double(size) - height) / 2,
                       width: width, height: height),
            from: .zero, operation: .sourceOver, fraction: 1)
        NSGraphicsContext.restoreGraphicsState()
        return bitmap.representation(using: .png, properties: [:])!
    }
    for size in [16, 32] {
        try artwork(size, small: true).write(to: URL(fileURLWithPath: "resources/app-icons/icon-\(size).png"))
    }
    let slots = [("ic10", 1024), ("ic14", 512), ("ic09", 512), ("ic13", 256),
                 ("ic08", 256), ("ic07", 128), ("ic12", 64), ("ic11", 32)]
    return try slots.map { type, size in
        Entry(type: type, body: try artwork(size, small: false))
    }
}

func argb(_ data: Data, size: Int) throws -> Data {
    guard let bitmap = NSBitmapImageRep(data: data), bitmap.pixelsWide == size,
          bitmap.pixelsHigh == size else { throw IconError("Invalid \(size)px reference") }
    var planes = [[UInt8]](repeating: [], count: 4)
    for y in 0..<size {
        for x in 0..<size {
            // colorAt returns an NSColor in Generic RGB (gamma 1.8), and converting it to deviceRGB
            // shifts the colors brighter. Store the PNG values as they are (iconutil does the same).
            var pixel = [Int](repeating: 0, count: 4)
            bitmap.getPixel(&pixel, atX: x, y: y)
            for (index, channel) in [3, 0, 1, 2].enumerated() {
                planes[index].append(UInt8(pixel[channel]))
            }
        }
    }
    // RLE-encode each ARGB plane as literals of at most 128 bytes.
    // Colors are not alpha-premultiplied. PNG in icp4 / icp5 gets garbled colors in IconServices.
    var body = Data("ARGB".utf8)
    for plane in planes {
        for start in stride(from: 0, to: plane.count, by: 128) {
            let end = min(start + 128, plane.count)
            body.append(UInt8(end - start - 1))
            body.append(contentsOf: plane[start..<end])
        }
    }
    return body
}

func render(_ image: NSImage?, icon: IconRef? = nil, size: Int, scale: Int = 1) throws -> NSBitmapImageRep {
    let pixels = size * scale
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: pixels * 4, bitsPerPixel: 32)!
    bitmap.bitmapData!.initialize(repeating: 0, count: bitmap.bytesPerRow * pixels)
    bitmap.size = NSSize(width: size, height: size)
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    var rect = CGRect(x: 0, y: 0, width: size, height: size)
    if let icon {
        let status = PlotIconRefInContext(NSGraphicsContext.current!.cgContext, &rect, 0, 0, nil, 0, icon)
        guard status == noErr else { throw IconError("IconServices draw failed: \(status)") }
    } else {
        image!.draw(in: rect, from: .zero, operation: .copy, fraction: 1)
    }
    guard (0..<pixels).contains(where: { y in
        (0..<pixels).contains { x in bitmap.colorAt(x: x, y: y)!.alphaComponent > 0 }
    }) else { throw IconError("Empty native rendering; verify access to macOS IconServices") }
    return bitmap
}

func verify(_ path: URL, entries: [Entry]) throws {
    let fm = FileManager.default
    let data = try Data(contentsOf: path)
    var icon: IconRef?
    // A deprecated API, but it goes straight through the decoder that reproduces the small-size
    // color garbling ImageIO misses. Unlike NSWorkspace, it does not depend on the frame and
    // shadow the OS adds, or on caches.
    let status = data.withUnsafeBytes { raw in
        GetIconRefFromIconFamilyPtr(UnsafePointer(OpaquePointer(raw.baseAddress!)), data.count, &icon)
    }
    guard status == noErr, let icon else { throw IconError("IconServices load failed: \(status)") }
    defer { ReleaseIconRef(icon) }
    // There is no dedicated 64pt slot, so scale down the 128pt image of the same scale.
    let normalSlots = [64: "ic07", 128: "ic07", 256: "ic08", 512: "ic09"]
    let retinaSlots = [16: "ic11", 32: "ic12", 64: "ic13", 128: "ic13", 256: "ic14", 512: "ic10"]
    var failures: [String] = []
    for size in [16, 32, 64, 128, 256, 512] {
        for scale in [1, 2] {
            let pixels = size * scale
            let data: Data
            if scale == 1 && size <= 32 {
                data = try reference(pixels)
            } else {
                // Even with the same physical px, the normal and Retina images are chosen separately.
                let slot = (scale == 1 ? normalSlots : retinaSlots)[size]
                guard let entry = entries.first(where: { $0.type == slot }) else {
                    throw IconError("Missing \(pixels)px slot")
                }
                data = entry.body
            }
            guard let expected = NSImage(data: data) else { throw IconError("Unreadable reference") }
            let a = try render(nil, icon: icon, size: size, scale: scale)
            let b = try render(expected, size: size, scale: scale)
            let count = pixels * pixels * 4
            let error = (0..<count).reduce(0) { $0 + abs(Int(a.bitmapData![$1]) - Int(b.bitmapData![$1])) }
            let meanError = Double(error) / Double(count)
            let label = "\(size)pt @\(scale)x (\(pixels)px)"
            // Allow only the differences from semi-transparent corner pixels and scaling (each channel 0-255).
            // Even a gamma mix-up can come to only about 5, depending on the glyph.
            if meanError <= 4 {
                print("PASS \(label), mean channel error \(meanError)")
            } else {
                failures.append("\(label): mean channel error \(meanError) exceeds 4")
                // Save only the failed images, so they can be inspected by eye in CI or locally.
                let output = URL(fileURLWithPath: ProcessInfo.processInfo.environment["ICON_ARTIFACTS"] ?? NSTemporaryDirectory())
                try fm.createDirectory(at: output, withIntermediateDirectories: true)
                for (name, bitmap) in [("actual", a), ("expected", b)] {
                    try bitmap.representation(using: .png, properties: [:])!
                        .write(to: output.appendingPathComponent("icon-\(size)pt-\(scale)x-\(name).png"))
                }
            }
        }
    }
    guard failures.isEmpty else { throw IconError(failures.joined(separator: "\n")) }
    guard entries.first?.type == "ic10", !entries.contains(where: { ["icp4", "icp5", "icp6"].contains($0.type) }),
          entries.filter({ $0.type == "ic04" }).count == 1,
          entries.filter({ $0.type == "ic05" }).count == 1 else {
        throw IconError("Expected largest-first ICNS with ic04 / ic05 small icons")
    }
}

func verifyCatalog(_ path: URL) throws {
    let fm = FileManager.default
    let directory = fm.temporaryDirectory.appendingPathComponent("beckwell-icon-apps-\(UUID().uuidString)")
    try fm.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: directory) }
    let plistData = try Data(contentsOf: URL(fileURLWithPath: "src-tauri/Info.plist"))
    let extra = try PropertyListSerialization.propertyList(from: plistData, format: nil) as! [String: Any]
    let configData = try Data(contentsOf: URL(fileURLWithPath: "src-tauri/tauri.conf.json"))
    let config = try JSONSerialization.jsonObject(with: configData) as! [String: Any]
    let bundle = config["bundle"] as? [String: Any]
    let resources = bundle?["resources"] as? [String: String]
    guard extra["CFBundleIconName"] as? String == "Beckwell",
          resources?["icons/Assets.car"] == "Assets.car" else {
        throw IconError("Assets.car must be bundled at the resource root with CFBundleIconName=Beckwell")
    }
    func appIcon(_ name: String, png: Data? = nil, catalog: Bool = false) throws -> NSImage {
        let app = directory.appendingPathComponent("\(name).app")
        let contents = app.appendingPathComponent("Contents")
        try fm.createDirectory(at: contents.appendingPathComponent("Resources"), withIntermediateDirectories: true)
        try fm.createDirectory(at: contents.appendingPathComponent("MacOS"), withIntermediateDirectories: true)
        // Build the minimal app structure that can load the icon. It is not run.
        try fm.copyItem(at: URL(fileURLWithPath: "/usr/bin/true"), to: contents.appendingPathComponent("MacOS/probe"))
        var plist: [String: Any] = ["CFBundleIdentifier": "com.ytyng.beckwell.icon-probe.\(UUID().uuidString)",
            "CFBundleName": "IconProbe", "CFBundlePackageType": "APPL", "CFBundleExecutable": "probe",
            "CFBundleIconFile": png == nil ? "icon.icns" : "reference.png"]
        if let png {
            try png.write(to: contents.appendingPathComponent("Resources/reference.png"))
        } else {
            try fm.copyItem(at: path, to: contents.appendingPathComponent("Resources/icon.icns"))
        }
        if catalog {
            plist.merge(extra) { _, new in new }
            try fm.copyItem(at: path.deletingLastPathComponent().appendingPathComponent("Assets.car"),
                            to: contents.appendingPathComponent("Resources/Assets.car"))
        }
        try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)
            .write(to: contents.appendingPathComponent("Info.plist"))
        return NSWorkspace.shared.icon(forFile: app.path)
    }
    let actual = try appIcon("Actual", catalog: true)
    let fallback = try appIcon("Fallback")
    var failures: [String] = []
    // Require full-bleed display identical to the PNG in small lists, and rendering identical to the same ICNS at large sizes.
    for (size, scale) in [(16, 1), (20, 1), (32, 1), (48, 2), (64, 2), (128, 1), (128, 2)] {
        let expected = size <= 32 ? try appIcon("Reference-\(size)", png: reference(size == 16 ? 16 : 32)) : fallback
        let a = try render(actual, size: size, scale: scale)
        let b = try render(expected, size: size, scale: scale)
        let count = a.bytesPerRow * a.pixelsHigh
        let error = Double((0..<count).reduce(0) { $0 + abs(Int(a.bitmapData![$1]) - Int(b.bitmapData![$1])) }) / Double(count)
        let label = "App \(size)pt @\(scale)x"
        if error <= 2 {
            print("PASS \(label), mean channel error \(error)")
        } else {
            failures.append("\(label): mean channel error \(error) exceeds 2")
        }
        if error > 2 || ProcessInfo.processInfo.environment["ICON_ARTIFACTS"] != nil {
            let output = URL(fileURLWithPath: ProcessInfo.processInfo.environment["ICON_ARTIFACTS"] ?? NSTemporaryDirectory())
            try fm.createDirectory(at: output, withIntermediateDirectories: true)
            for (name, bitmap) in [("actual", a), ("expected", b)] {
                try bitmap.representation(using: .png, properties: [:])!
                    .write(to: output.appendingPathComponent("app-icon-\(size)pt-\(scale)x-\(name).png"))
            }
        }
    }
    guard failures.isEmpty else { throw IconError(failures.joined(separator: "\n")) }
}

do {
    let args = Array(CommandLine.arguments.dropFirst())
    let repair = args.first == "--repair"
    let catalog = args.first == "--catalog"
    let generate = args.first == "--generate"
    let path = URL(fileURLWithPath: args.dropFirst(repair || catalog || generate ? 1 : 0).first ?? "src-tauri/icons/icon.icns")
    var entries = try generate ? generateArtwork() : readEntries(Data(contentsOf: path))
    for entry in entries where entry.body.prefix(8) == Data([137, 80, 78, 71, 13, 10, 26, 10]) {
        try validatePNGColorSpace(entry.body, name: entry.type)
    }
    for size in [16, 32] { try validatePNGColorSpace(reference(size), name: "icon-\(size).png") }
    if repair || generate {
        entries.removeAll { ["icp4", "icp5", "icp6", "ic04", "ic05"].contains($0.type) }
        entries.append(Entry(type: "ic05", body: try argb(reference(32), size: 32)))
        entries.append(Entry(type: "ic04", body: try argb(reference(16), size: 16)))
        try chunk("icns", entries.reduce(Data()) { $0 + chunk($1.type, $1.body) }).write(to: path, options: .atomic)
        print("Repaired \(path.path)")
        try buildCatalog(entries, beside: path)
    } else if catalog {
        try buildCatalog(entries, beside: path)
    } else {
        try verify(path, entries: entries)
        try verifyCatalog(path)
    }
} catch {
    fputs("\(error)\n", stderr)
    exit(1)
}
