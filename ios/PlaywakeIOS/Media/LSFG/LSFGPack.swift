import Foundation
import Metal

/// A package prepared locally from the user's Lossless Scaling installation.
struct LSFGPack: Decodable {
    let version: Int
    let libraries: [String: Data]
    let groups: [String: [Int]]

    static let isSupported: Bool = {
        #if targetEnvironment(simulator)
        false
        #else
        MTLCreateSystemDefaultDevice()?.supportsFamily(.apple7) == true
        #endif
    }()

    private static let maximumSize = 8 * 1024 * 1024
    private static var installedURL: URL {
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-autolab"),
           let path = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)["labLSFGPackage"] as? String {
            return URL(fileURLWithPath: path)
        }
        #endif
        return URL.applicationSupportDirectory.appending(path: "Playwake-LSFG.playwake-lsfg")
    }

    static var isInstalled: Bool { FileManager.default.fileExists(atPath: installedURL.path) }

    static func install(from url: URL) throws {
        let accessed = url.startAccessingSecurityScopedResource()
        defer { if accessed { url.stopAccessingSecurityScopedResource() } }
        let (data, pack) = try read(url)
        guard isSupported, let device = MTLCreateSystemDefaultDevice() else {
            throw LSFGError.metal("This GPU does not support LSFG.")
        }
        let ids = LSFG31Shaders.allIDs(fp16: true, performance: true)
            .union(LSFG31Shaders.allIDs(fp16: true, performance: false))
        _ = try LSFGKernels(pack: pack, ids: ids, device: device)
        let destination = installedURL
        try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: destination, options: .atomic)
    }

    static func installed() throws -> LSFGPack { try read(installedURL).1 }

    private static func read(_ url: URL) throws -> (Data, LSFGPack) {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        guard let data = try handle.read(upToCount: maximumSize + 1), data.count <= maximumSize,
              let pack = try? PropertyListDecoder().decode(Self.self, from: data), pack.version == 1,
              let ios = pack.libraries["iphoneos"], !ios.isEmpty,
              let catalyst = pack.libraries["maccatalyst"], !catalyst.isEmpty else {
            throw LSFGError.metal("Choose a Playwake LSFG package created with prepare-lsfg.py.")
        }
        return (data, pack)
    }

    fileprivate var libraryData: Data {
        #if targetEnvironment(macCatalyst) || os(macOS)
        libraries["maccatalyst"]!
        #else
        libraries["iphoneos"]!
        #endif
    }
}

/// Metal pipeline table consumed by the upstream LSFGCore pass graph.
public struct LSFGKernels {
    struct Kernel {
        let pipeline: MTLComputePipelineState
        let threadgroupSize: MTLSize
    }

    let device: MTLDevice
    private let kernels: [UInt32: Kernel]

    init(pack: LSFGPack, ids: Set<UInt32>, device: MTLDevice) throws {
        self.device = device
        let library = try device.makeLibrary(data: pack.libraryData.withUnsafeBytes { DispatchData(bytes: $0) })
        var kernels: [UInt32: Kernel] = [:]
        for id in ids.sorted() {
            guard let function = library.makeFunction(name: "lsfg_\(id)"),
                  let size = pack.groups[String(id)], size.count == 3,
                  size.allSatisfy({ (1...1024).contains($0) }) else {
                throw LSFGError.metal("Missing LSFG kernel or threadgroup size for \(id).")
            }
            let pipeline = try device.makeComputePipelineState(function: function)
            let limit = device.maxThreadsPerThreadgroup
            guard size[0] <= limit.width, size[1] <= limit.height, size[2] <= limit.depth,
                  size[0] * size[1] * size[2] <= pipeline.maxTotalThreadsPerThreadgroup else {
                throw LSFGError.metal("Invalid LSFG threadgroup size for \(id).")
            }
            kernels[id] = Kernel(pipeline: pipeline, threadgroupSize: MTLSize(width: size[0], height: size[1], depth: size[2]))
        }
        self.kernels = kernels
    }

    subscript(id: UInt32) -> Kernel { kernels[id]! }
}

enum LSFGError: LocalizedError {
    case metal(String)

    var errorDescription: String? {
        switch self { case .metal(let details): details }
    }
}
