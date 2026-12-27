// swift-tools-version: 6.0
import PackageDescription

// ffi/generate-swift.sh, called by build.sh, makes this library and the code in Sources/PdfappFFI and
// Sources/PdfappCore. Run it once before opening the package.
let bridge = "\(Context.packageDirectory)/ffi/target/swift/libpdfapp_ffi.a"

// With the second, an error names a source file without the folder of whoever built the app.
let settings: [SwiftSetting] = [.swiftLanguageMode(.v5), .enableUpcomingFeature("ConciseMagicFile")]

let package = Package(
    name: "Pdfapp",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "Pdfapp", targets: ["Pdfapp"])],
    targets: [
        .systemLibrary(name: "PdfappFFI", path: "Sources/PdfappFFI"),
        .target(
            name: "PdfappCore",
            dependencies: ["PdfappFFI"],
            swiftSettings: settings,
            linkerSettings: [
                .unsafeFlags([bridge]),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("IOKit"),
            ]
        ),
        .executableTarget(
            name: "Pdfapp",
            dependencies: ["PdfappCore"],
            swiftSettings: settings
        ),
        .testTarget(
            name: "PdfappTests",
            dependencies: ["Pdfapp"],
            swiftSettings: settings
        ),
    ]
)
