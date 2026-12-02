import Foundation

@main
struct DumpLSFGShaders {
    static func main() {
        do {
            try dump()
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(1)
        }
    }

    private static func dump() throws {
        guard CommandLine.arguments.count == 3 else { throw ParseError.malformed("Expected Lossless.dll and a destination") }
        let dll = URL(fileURLWithPath: CommandLine.arguments[1])
        let directory = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
        let ids = LSFG31Shaders.allIDs(fp16: true, performance: true)
            .union(LSFG31Shaders.allIDs(fp16: true, performance: false))
        let file = try Data(contentsOf: dll, options: .mappedIfSafe)
        var resources: [UInt32: Data] = [:]
        for resource in try PEFile.resources(in: file) {
            guard case .id(PEFile.rtRCData) = resource.type, case .id(let id) = resource.name,
                  ids.contains(id), resource.data.starts(with: [0x03, 0x02, 0x23, 0x07]) else { continue }
            resources[id] = resource.data
        }
        for id in ids.sorted() {
            guard let shader = resources[id] else { throw ParseError.malformed("Lossless.dll lacks LSFG 3.1 shader \(id)") }
            try shader.write(to: directory.appending(path: "\(id).spv"))
        }
    }
}
