import MetalKit
import SeeMyMacCore

/// Draws the Mac's screen with Metal. The picture lives in one texture the size of the
/// Mac's screen. Each update copies in only the areas that changed, straight from the Rust
/// session's buffer. The view is the size of the phone's screen and draws the part of the
/// picture that is showing, at the current zoom.
@MainActor
final class ScreenRenderer: NSObject, MTKViewDelegate {
    let view: MTKView
    private let queue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private let sampler: MTLSamplerState
    private var texture: MTLTexture?
    private var version: UInt64 = 0
    /// The texture changed since its smaller mipmap levels were made.
    private var mipsStale = false

    /// Where the picture lies in the view, in points. Set by the scroll view as it zooms
    /// and scrolls.
    var pictureRect = CGRect.zero {
        didSet { if pictureRect != oldValue { view.setNeedsDisplay() } }
    }

    init?(frame: CGRect = .zero) {
        guard let device = MTLCreateSystemDefaultDevice(),
              let queue = device.makeCommandQueue(),
              let library = try? device.makeLibrary(source: Self.shaders, options: nil) else {
            Log.screen.error("Metal setup failed: no device, queue or shaders")
            return nil
        }
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = library.makeFunction(name: "screen_vertex")
        desc.fragmentFunction = library.makeFunction(name: "screen_fragment")
        desc.colorAttachments[0].pixelFormat = .bgra8Unorm
        let samp = MTLSamplerDescriptor()
        // Mipmaps keep text legible when a large screen is shrunk to fit the phone.
        samp.minFilter = .linear
        samp.magFilter = .linear
        samp.mipFilter = .linear
        samp.sAddressMode = .clampToEdge
        samp.tAddressMode = .clampToEdge
        guard let pipeline = try? device.makeRenderPipelineState(descriptor: desc),
              let sampler = device.makeSamplerState(descriptor: samp) else {
            Log.screen.error("Metal setup failed: no pipeline or sampler")
            return nil
        }
        self.queue = queue
        self.pipeline = pipeline
        self.sampler = sampler

        view = MTKView(frame: frame, device: device)
        super.init()
        view.colorPixelFormat = .bgra8Unorm
        // The Mac's pixels are sRGB, as they were drawn there.
        (view.layer as? CAMetalLayer)?.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        view.clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        view.framebufferOnly = true
        view.isOpaque = true
        view.isUserInteractionEnabled = false
        // Draw only when something changed.
        view.isPaused = true
        view.enableSetNeedsDisplay = true
        view.delegate = self
    }

    /// Forget the picture: a new connection starts from nothing.
    func reset() {
        texture = nil
        version = 0
        view.setNeedsDisplay()
    }

    /// Copy in what changed in the session's picture. Returns the picture's size (zero
    /// before the first one).
    func update(from session: OpaquePointer) -> CGSize {
        var info = smm_session_frame_info(session)
        // Twice at most: the size can change between asking for it and uploading.
        for _ in 0..<2 {
            guard info.width > 0, info.height > 0 else { return .zero }
            var everything = false
            if texture?.width != Int(info.width) || texture?.height != Int(info.height) {
                texture = makeTexture(width: Int(info.width), height: Int(info.height))
                everything = true
            }
            guard texture != nil else { return .zero }
            let ctx = Unmanaged.passUnretained(self).toOpaque()
            let got = smm_session_upload(session, info.width, info.height, version, everything, { ctx, rect, pixels, stride in
                guard let ctx, let pixels else { return }
                // Called during smm_session_upload, on this (the main) thread.
                MainActor.assumeIsolated {
                    Unmanaged<ScreenRenderer>.fromOpaque(ctx).takeUnretainedValue().copy(rect, pixels, stride)
                }
            }, ctx)
            if got.width == info.width, got.height == info.height {
                if got.version != version {
                    if version == 0 { Log.screen.info("First picture: \(got.width)x\(got.height), version \(got.version)") }
                    version = got.version
                    view.setNeedsDisplay()
                }
                return CGSize(width: Int(got.width), height: Int(got.height))
            }
            info = got
        }
        return CGSize(width: texture?.width ?? 0, height: texture?.height ?? 0)
    }

    private func copy(_ r: SmmRect, _ pixels: UnsafePointer<UInt8>, _ bytesPerRow: Int) {
        let region = MTLRegionMake2D(Int(r.x), Int(r.y), Int(r.width), Int(r.height))
        texture?.replace(region: region, mipmapLevel: 0, withBytes: pixels, bytesPerRow: bytesPerRow)
        mipsStale = true
    }

    private func makeTexture(width: Int, height: Int) -> MTLTexture? {
        let desc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height,
                                                            mipmapped: true)
        desc.usage = .shaderRead
        // Shared: the CPU writes changed areas straight in (Apple GPUs share memory).
        desc.storageMode = .shared
        let texture = view.device?.makeTexture(descriptor: desc)
        if texture == nil {
            Log.screen.error("Could not make a \(width)x\(height) texture")
        } else {
            Log.screen.info("Made a \(width)x\(height) texture (\(desc.mipmapLevelCount) levels)")
        }
        return texture
    }

    // Compiled when the app starts (a few milliseconds), so building the app needs no
    // Metal toolchain. It draws the Mac's screen as one textured quad; `rect` is where the
    // picture lies in the view, in normalised device coordinates: left, top, right, bottom.
    private static let shaders = """
    #include <metal_stdlib>
    using namespace metal;

    struct Vertex {
        float4 position [[position]];
        float2 uv;
    };

    vertex Vertex screen_vertex(uint id [[vertex_id]], constant float4 &rect [[buffer(0)]]) {
        // A triangle strip: top-left, top-right, bottom-left, bottom-right.
        float2 uv = float2(id & 1, id >> 1);
        Vertex v;
        v.position = float4(mix(rect.x, rect.z, uv.x), mix(rect.y, rect.w, uv.y), 0, 1);
        v.uv = uv;
        return v;
    }

    fragment float4 screen_fragment(Vertex in [[stage_in]], texture2d<float> picture [[texture(0)]],
                                    sampler s [[sampler(0)]]) {
        return picture.sample(s, in.uv);
    }
    """

    // MARK: MTKViewDelegate

    nonisolated func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {}

    nonisolated func draw(in view: MTKView) {
        MainActor.assumeIsolated { render() }
    }

    private func render() {
        guard let pass = view.currentRenderPassDescriptor, let drawable = view.currentDrawable,
              let commands = queue.makeCommandBuffer() else { return }
        if let texture, mipsStale, texture.mipmapLevelCount > 1, let blit = commands.makeBlitCommandEncoder() {
            blit.generateMipmaps(for: texture)
            blit.endEncoding()
            mipsStale = false
        }
        guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }
        let b = view.bounds
        if let texture, !pictureRect.isEmpty, b.width > 0, b.height > 0 {
            // Points to normalised device coordinates (y up).
            var rect = SIMD4<Float>(Float(pictureRect.minX / b.width * 2 - 1), Float(1 - pictureRect.minY / b.height * 2),
                                    Float(pictureRect.maxX / b.width * 2 - 1), Float(1 - pictureRect.maxY / b.height * 2))
            encoder.setRenderPipelineState(pipeline)
            encoder.setVertexBytes(&rect, length: MemoryLayout<SIMD4<Float>>.size, index: 0)
            encoder.setFragmentTexture(texture, index: 0)
            encoder.setFragmentSamplerState(sampler, index: 0)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        }
        encoder.endEncoding()
        commands.present(drawable)
        commands.commit()
    }
}
