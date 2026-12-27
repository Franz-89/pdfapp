// swift-tools-version: 6.0
import PackageDescription

// ffi/generate-swift.sh, called by build.sh, makes this library and the code in Sources/PdfappFFI and
// Sources/PdfappCore. Run it once before opening the package.
let bridge = "\(Context.packageDirectory)/ffi/target/swift/libpdfapp_ffi.a"

let package = Package(
    name: "Pdfapp",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "Pdfapp", targets: ["Pdfapp"])],
    targets: [
        .systemLibrary(name: "PdfappFFI", path: "Sources/PdfappFFI"),
        .target(
            name: "PdfappCore",
            dependencies: ["PdfappFFI"],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .unsafeFlags([bridge]),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("IOKit"),
            ]
        ),
        .executableTarget(
            name: "Pdfapp",
            dependencies: ["PdfappCore"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        .testTarget(
            name: "PdfappTests",
            dependencies: ["Pdfapp"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
