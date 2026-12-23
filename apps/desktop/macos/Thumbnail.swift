// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Finder's picture of a CNDT project: the PNG saved inside it (decision
// 0025), read straight from the zip file (PKWARE's APPNOTE), so nothing of
// the model is opened or rebuilt.

import AppKit
import Compression
import QuickLookThumbnailing

private let entry = "extensions/preview/thumbnail.png"
/// Larger than any thumbnail the app writes.
private let largest = 4 * 1024 * 1024

private struct NoPicture: Error {}

private func thumbnailPNG(_ url: URL) throws -> Data {
    let file = [UInt8](try Data(contentsOf: url, options: .mappedIfSafe))
    func number(_ at: Int, _ bytes: Int) throws -> Int {
        guard at >= 0, at + bytes <= file.count else { throw NoPicture() }
        return (0..<bytes).reduce(0) { $0 | Int(file[at + $1]) << (8 * $1) }
    }
    // The end-of-directory record is last, before at most a 64 KiB comment.
    var end = file.count - 22
    while end >= 0, end > file.count - 22 - 65536, try number(end, 4) != 0x0605_4b50 { end -= 1 }
    guard try number(end, 4) == 0x0605_4b50 else { throw NoPicture() }
    var at = try number(end + 16, 4)
    for _ in 0..<(try number(end + 10, 2)) {
        guard try number(at, 4) == 0x0201_4b50 else { throw NoPicture() }
        let method = try number(at + 10, 2)
        let packed = try number(at + 20, 4)
        let size = try number(at + 24, 4)
        let nameLength = try number(at + 28, 2)
        let skip = try number(at + 30, 2) + number(at + 32, 2)
        let local = try number(at + 42, 4)
        guard at + 46 + nameLength <= file.count else { throw NoPicture() }
        let name = String(decoding: file[(at + 46)..<(at + 46 + nameLength)], as: UTF8.self)
        at += 46 + nameLength + skip
        if name != entry { continue }
        let start = try local + 30 + number(local + 26, 2) + number(local + 28, 2)
        guard size > 0, size <= largest, packed > 0, start + packed <= file.count else { throw NoPicture() }
        let body = Array(file[start..<(start + packed)])
        if method == 0 { return Data(body) }
        guard method == 8 else { throw NoPicture() }
        var out = [UInt8](repeating: 0, count: size)
        // COMPRESSION_ZLIB is raw deflate, which is what a zip holds.
        let written = compression_decode_buffer(&out, size, body, body.count, nil, COMPRESSION_ZLIB)
        guard written == size else { throw NoPicture() }
        return Data(out)
    }
    throw NoPicture()
}

@objc(ThumbnailProvider)
final class ThumbnailProvider: QLThumbnailProvider {
    override func provideThumbnail(
        for request: QLFileThumbnailRequest,
        _ handler: @escaping (QLThumbnailReply?, Error?) -> Void
    ) {
        do {
            guard let image = NSImage(data: try thumbnailPNG(request.fileURL)),
                image.size.width > 0, image.size.height > 0
            else { throw NoPicture() }
            let scale = min(
                request.maximumSize.width / image.size.width,
                request.maximumSize.height / image.size.height)
            let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
            handler(
                QLThumbnailReply(contextSize: size) {
                    image.draw(in: CGRect(origin: .zero, size: size))
                    return true
                }, nil)
        } catch {
            // Without a picture Finder shows the file type's icon.
            handler(nil, error)
        }
    }
}
