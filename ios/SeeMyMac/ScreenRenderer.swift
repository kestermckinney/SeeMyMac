import CoreVideo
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
    private let pipelineCache: PipelineCache
    private static let defaultCache = MTLCreateSystemDefaultDevice().map { PipelineCache(device: $0) }

    private struct Pipelines: Sendable {
        let screen: MTLRenderPipelineState
        let convert: MTLRenderPipelineState
        let sampler: MTLSamplerState
    }

    /// One cache for the renderer's Metal device. Preparation owns no session or view.
    @MainActor
    private final class PipelineCache {
        let device: MTLDevice
        private(set) var pipelines: Pipelines?
        private var preparing = false

        init(device: MTLDevice) {
            self.device = device
        }

        func prepare() {
            guard pipelines == nil, !preparing else { return }
            preparing = true
            let device = device
            let build = Task.detached(priority: .userInitiated) {
                ScreenRenderer.makePipelines(device: device)
            }
            Task {
                pipelines = await build.value
                preparing = false
            }
        }
    }

    static func prepare() {
        defaultCache?.prepare()
    }

    private var texture: MTLTexture?
    private var version: UInt64 = 0
    /// The texture changed since its smaller mipmap levels were made.
    private var mipsStale = false
    /// Apple High Performance: wraps the GPU-decoded pictures as Metal textures.
    private var textureCache: CVMetalTextureCache?
    /// The newest GPU-decoded picture, copied into `texture` (by the GPU) at the next draw.
    private var pendingFrame: HardwareFrame?
    /// This session's pictures come decoded on the GPU, so the CPU upload path is skipped
    /// (it would only mark a newer GPU picture as seen without drawing it).
    private var onGPU = false
    /// Pictures drawn since `takeDraws`, for the stats overlay.
    private var draws = 0
    static let traceFrames = ProcessInfo.processInfo.environment["SEEMYMAC_SESSION_TIMING"] == "1"
    private var textureVersion: UInt64 = 0
    private(set) var submittedVersion: UInt64 = 0

    /// Where the picture lies in the view, in points. Set by the scroll view as it zooms
    /// and scrolls.
    var pictureRect = CGRect.zero {
        didSet { if pictureRect != oldValue { view.setNeedsDisplay() } }
    }
    /// The part of the view the picture may be drawn in, in points: where the display shown
    /// lies, when only one of the remote computer's displays is shown. Empty: no limit.
    var clipRect = CGRect.zero {
        didSet { if clipRect != oldValue { view.setNeedsDisplay() } }
    }

    private nonisolated static func makePipelines(device: MTLDevice) -> Pipelines? {
        guard let library = try? device.makeLibrary(source: shaders, options: nil) else {
            Log.screen.error("Metal setup failed: could not compile shaders")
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
        let convert = MTLRenderPipelineDescriptor()
        convert.vertexFunction = desc.vertexFunction
        convert.fragmentFunction = library.makeFunction(name: "yuv_fragment")
        convert.colorAttachments[0].pixelFormat = .bgra8Unorm
        guard let pipeline = try? device.makeRenderPipelineState(descriptor: desc),
              let convertPipeline = try? device.makeRenderPipelineState(descriptor: convert),
              let sampler = device.makeSamplerState(descriptor: samp) else {
            Log.screen.error("Metal setup failed: no pipeline or sampler")
            return nil
        }
        return Pipelines(screen: pipeline, convert: convertPipeline, sampler: sampler)
    }

    init?(frame: CGRect = .zero) {
        guard let cache = Self.defaultCache, let queue = cache.device.makeCommandQueue() else {
            Log.screen.error("Metal setup failed: no device or command queue")
            return nil
        }
        self.queue = queue
        self.pipelineCache = cache
        cache.prepare()

        view = MTKView(frame: frame, device: cache.device)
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

    /// Pictures drawn since the last call.
    func takeDraws() -> Int {
        defer { draws = 0 }
        return draws
    }

    /// Forget the picture: a new connection starts from nothing.
    func reset() {
        texture = nil
        pendingFrame = nil
        onGPU = false
        version = 0
        textureVersion = 0
        submittedVersion = 0
        draws = 0
        view.setNeedsDisplay()
    }

    /// Copy in what changed in the session's picture. Returns the picture's size (zero
    /// before the first one).
    func update(from session: OpaquePointer) -> CGSize {
        guard pipelineCache.pipelines != nil else { return .zero }
        // Decoded on the GPU (Apple High Performance): no CPU copy at all.
        var frameInfo = SmmFrameInfo()
        if let raw = smm_session_copy_hardware_frame(session, version, &frameInfo) {
            let buffer = Unmanaged<CVPixelBuffer>.fromOpaque(raw).takeRetainedValue()
            onGPU = true
            return show(buffer, version: frameInfo.version)
        }
        if onGPU {
            return CGSize(width: texture?.width ?? 0, height: texture?.height ?? 0)
        }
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
                    if Self.traceFrames { textureVersion = got.version }
                    // Now, not at the next screen refresh: one refresh less of delay.
                    view.draw()
                }
                return CGSize(width: Int(got.width), height: Int(got.height))
            }
            info = got
        }
        return CGSize(width: texture?.width ?? 0, height: texture?.height ?? 0)
    }

    /// Take a GPU-decoded picture: wrap it (each plane, for YUV) as textures and draw it.
    private func show(_ buffer: CVPixelBuffer, version newVersion: UInt64) -> CGSize {
        let (w, h) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer))
        let keep = CGSize(width: texture?.width ?? 0, height: texture?.height ?? 0)
        if textureCache == nil, let device = view.device {
            CVMetalTextureCacheCreate(nil, nil, device, nil, &textureCache)
        }
        guard let cache = textureCache, let frame = HardwareFrame(buffer, cache: cache) else {
            let code = CVPixelBufferGetPixelFormatType(buffer)
            Log.screen.error("Could not use a \(w)x\(h) decoded picture (format \(fourCC(code), privacy: .public)) as a texture")
            return keep
        }
        if texture?.width != w || texture?.height != h {
            texture = makeTexture(width: w, height: h)
        }
        if version == 0 {
            Log.screen.info("First picture (decoded on the GPU): \(w)x\(h) \(fourCC(CVPixelBufferGetPixelFormatType(buffer)), privacy: .public), version \(newVersion)")
        }
        // An older picture still waiting is simply replaced: only the newest is shown.
        pendingFrame = frame
        version = newVersion
        // Now, not at the next screen refresh: one refresh less of delay.
        view.draw()
        return CGSize(width: w, height: h)
    }

    private func copy(_ r: SmmRect, _ pixels: UnsafePointer<UInt8>, _ bytesPerRow: Int) {
        let region = MTLRegionMake2D(Int(r.x), Int(r.y), Int(r.width), Int(r.height))
        texture?.replace(region: region, mipmapLevel: 0, withBytes: pixels, bytesPerRow: bytesPerRow)
        mipsStale = true
    }

    private func makeTexture(width: Int, height: Int) -> MTLTexture? {
        let desc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height,
                                                            mipmapped: true)
        // Render target: YUV pictures are converted while being drawn into it.
        desc.usage = [.shaderRead, .renderTarget]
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

    // Compiled during connection setup, so building the app needs no Metal toolchain.
    // The shader draws the Mac's screen as one textured quad; `rect` is where the
    // picture lies in the view, in normalised device coordinates: left, top, right, bottom.
    private nonisolated static let shaders = """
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

    // YUV (luma plane, then the interleaved chroma plane) to RGB, for VideoToolbox's own
    // output. The range and matrix come with each picture (see YUVConversion).
    struct Conversion {
        float y_offset, y_scale, c_offset, c_scale;
        float r_cr, g_cb, g_cr, b_cb;
    };

    fragment float4 yuv_fragment(Vertex in [[stage_in]], texture2d<float> luma [[texture(0)]],
                                 texture2d<float> chroma [[texture(1)]], sampler s [[sampler(0)]],
                                 constant Conversion &c [[buffer(0)]]) {
        float y = (luma.sample(s, in.uv).r - c.y_offset) * c.y_scale;
        float2 cbcr = (chroma.sample(s, in.uv).rg - c.c_offset) * c.c_scale;
        float3 rgb = float3(y + c.r_cr * cbcr.y,
                            y - c.g_cb * cbcr.x - c.g_cr * cbcr.y,
                            y + c.b_cb * cbcr.x);
        return float4(saturate(rgb), 1);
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
        if let pipelines = pipelineCache.pipelines, let frame = pendingFrame, let texture,
           frame.width == texture.width, frame.height == texture.height {
            if copyIn(frame, to: texture, commands, pipelines: pipelines) {
                mipsStale = true
                if Self.traceFrames { textureVersion = version }
                // The decoder may reuse the picture's memory once released: keep it until the copy is done.
                commands.addCompletedHandler { _ in _ = frame }
            }
            pendingFrame = nil
        }
        if let texture, mipsStale, texture.mipmapLevelCount > 1, let blit = commands.makeBlitCommandEncoder() {
            blit.generateMipmaps(for: texture)
            blit.endEncoding()
            mipsStale = false
        }
        guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }
        let b = view.bounds
        if let pipelines = pipelineCache.pipelines, let texture, !pictureRect.isEmpty, b.width > 0, b.height > 0 {
            // Points to normalised device coordinates (y up).
            var rect = SIMD4<Float>(Float(pictureRect.minX / b.width * 2 - 1), Float(1 - pictureRect.minY / b.height * 2),
                                    Float(pictureRect.maxX / b.width * 2 - 1), Float(1 - pictureRect.maxY / b.height * 2))
            if let scissor = scissor(in: b) {
                encoder.setScissorRect(scissor)
                encoder.setRenderPipelineState(pipelines.screen)
                encoder.setVertexBytes(&rect, length: MemoryLayout<SIMD4<Float>>.size, index: 0)
                encoder.setFragmentTexture(texture, index: 0)
                encoder.setFragmentSamplerState(pipelines.sampler, index: 0)
                encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
                draws += 1
                if Self.traceFrames { submittedVersion = textureVersion }
            }
        }
        encoder.endEncoding()
        commands.present(drawable)
        commands.commit()
    }

    /// `clipRect` (or the whole view) in the drawable's pixels; nil when none of it is in view.
    private func scissor(in b: CGRect) -> MTLScissorRect? {
        let drawable = view.drawableSize
        let (sx, sy) = (drawable.width / b.width, drawable.height / b.height)
        let clip = clipRect.isEmpty ? b : clipRect.intersection(b)
        let x0 = max(0, Int((clip.minX * sx).rounded())), y0 = max(0, Int((clip.minY * sy).rounded()))
        let x1 = min(Int(drawable.width), Int((clip.maxX * sx).rounded())), y1 = min(Int(drawable.height), Int((clip.maxY * sy).rounded()))
        guard x1 > x0, y1 > y0 else { return nil }
        return MTLScissorRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
    }

    /// Copy a GPU-decoded picture into `texture`: a plain copy for BGRA, a conversion for YUV.
    private func copyIn(_ frame: HardwareFrame, to texture: MTLTexture, _ commands: MTLCommandBuffer,
                        pipelines: Pipelines) -> Bool {
        switch frame.planes {
        case .bgra(let source):
            guard let blit = commands.makeBlitCommandEncoder() else { return false }
            blit.copy(from: source, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                      sourceSize: MTLSize(width: texture.width, height: texture.height, depth: 1),
                      to: texture, destinationSlice: 0, destinationLevel: 0, destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0))
            blit.endEncoding()
        case .yuv(let luma, let chroma, var conversion):
            let pass = MTLRenderPassDescriptor()
            pass.colorAttachments[0].texture = texture
            pass.colorAttachments[0].loadAction = .dontCare
            pass.colorAttachments[0].storeAction = .store
            guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return false }
            // The whole texture: left, top, right, bottom in normalised device coordinates.
            var rect = SIMD4<Float>(-1, 1, 1, -1)
            encoder.setRenderPipelineState(pipelines.convert)
            encoder.setVertexBytes(&rect, length: MemoryLayout<SIMD4<Float>>.size, index: 0)
            encoder.setFragmentTexture(luma, index: 0)
            encoder.setFragmentTexture(chroma, index: 1)
            encoder.setFragmentSamplerState(pipelines.sampler, index: 0)
            encoder.setFragmentBytes(&conversion, length: MemoryLayout<YUVConversion>.size, index: 0)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            encoder.endEncoding()
        }
        return true
    }
}

/// A pixel format's four characters, for logs.
private func fourCC(_ code: OSType) -> String {
    String(decoding: withUnsafeBytes(of: code.bigEndian) { Array($0) }, as: UTF8.self)
}

/// How to turn one YUV picture's samples into RGB (laid out as `Conversion` in the shader).
private struct YUVConversion {
    var yOffset: Float, yScale: Float, cOffset: Float, cScale: Float
    var rCr: Float, gCb: Float, gCr: Float, bCb: Float

    /// `full`: full range (0-255) rather than video range (16-235, chroma 16-240).
    /// `matrix`: the picture's YCbCr matrix attachment; BT.709 when it has none.
    init(full: Bool, matrix: CFString?) {
        // 10-bit samples sit in the top bits of 16, so the 8-bit fractions hold for both.
        (yOffset, yScale) = full ? (0, 1) : (16 / 255, 255 / 219)
        (cOffset, cScale) = (128 / 255, full ? 1 : 255 / 224)
        switch matrix {
        case kCVImageBufferYCbCrMatrix_ITU_R_601_4?: (rCr, gCb, gCr, bCb) = (1.402, 0.344136, 0.714136, 1.772)
        case kCVImageBufferYCbCrMatrix_ITU_R_2020?: (rCr, gCb, gCr, bCb) = (1.4746, 0.164553, 0.571353, 1.8814)
        default: (rCr, gCb, gCr, bCb) = (1.5748, 0.187324, 0.468124, 1.8556)
        }
    }
}

/// A GPU-decoded picture wrapped as Metal textures (one per plane), kept alive until the
/// GPU has copied it.
private final class HardwareFrame: @unchecked Sendable {
    enum Planes {
        case bgra(MTLTexture)
        case yuv(luma: MTLTexture, chroma: MTLTexture, YUVConversion)
    }

    let buffer: CVPixelBuffer
    let planes: Planes
    let width: Int
    let height: Int
    /// The texture-cache wrappers; the textures are valid while these live.
    private let wrapped: [CVMetalTexture]

    init?(_ buffer: CVPixelBuffer, cache: CVMetalTextureCache) {
        func wrap(_ plane: Int, _ format: MTLPixelFormat) -> CVMetalTexture? {
            let planar = CVPixelBufferIsPlanar(buffer)
            let w = planar ? CVPixelBufferGetWidthOfPlane(buffer, plane) : CVPixelBufferGetWidth(buffer)
            let h = planar ? CVPixelBufferGetHeightOfPlane(buffer, plane) : CVPixelBufferGetHeight(buffer)
            var t: CVMetalTexture?
            guard CVMetalTextureCacheCreateTextureFromImage(nil, cache, buffer, nil, format, w, h, plane, &t) == kCVReturnSuccess else { return nil }
            return t
        }
        let code = CVPixelBufferGetPixelFormatType(buffer)
        let name = fourCC(code)
        self.buffer = buffer
        width = CVPixelBufferGetWidth(buffer)
        height = CVPixelBufferGetHeight(buffer)
        if code == kCVPixelFormatType_32BGRA {
            guard let t = wrap(0, .bgra8Unorm), let tex = CVMetalTextureGetTexture(t) else { return nil }
            wrapped = [t]
            planes = .bgra(tex)
            return
        }
        // Bi-planar YUV: "420f"/"444v"… are 8-bit, "xf20"/"x444"… 10-bit; "f" is full range.
        let tenBit = name.hasPrefix("x")
        let full = name.hasSuffix("f") || name.hasPrefix("xf")
        guard ["420", "422", "444", "xf2", "xf4", "x42", "x44"].contains(where: name.hasPrefix),
              let y = wrap(0, tenBit ? .r16Unorm : .r8Unorm), let c = wrap(1, tenBit ? .rg16Unorm : .rg8Unorm),
              let luma = CVMetalTextureGetTexture(y), let chroma = CVMetalTextureGetTexture(c) else { return nil }
        let matrix = CVBufferCopyAttachment(buffer, kCVImageBufferYCbCrMatrixKey, nil) as? String
        wrapped = [y, c]
        planes = .yuv(luma: luma, chroma: chroma, YUVConversion(full: full, matrix: matrix.map { $0 as CFString }))
    }
}
