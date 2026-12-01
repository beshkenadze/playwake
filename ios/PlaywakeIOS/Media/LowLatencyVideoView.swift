import AVFoundation
import QuartzCore
import SwiftUI
import WebRTC

struct LowLatencyVideoView: UIViewRepresentable {
    let renderer: LowLatencyVideoRenderer
    var upscaling = false
    var interpolation: VideoFrameInterpolation.Backend?

    func makeUIView(context: Context) -> DisplayView {
        let view = DisplayView(upscaling: upscaling, interpolation: interpolation)
        view.renderer = renderer
        if let sink = view.caMetalSink {
            renderer.attachCAMetal(sink)
        } else if let metal = view.metalView {
            renderer.attachMetal(metal)
        } else {
            renderer.attach(view.displayLayer, upscaling: upscaling)
        }
        return view
    }

    func updateUIView(_ uiView: DisplayView, context: Context) {
        uiView.renderer = renderer
    }

    static func dismantleUIView(_ uiView: DisplayView, coordinator: ()) {
        if let sink = uiView.caMetalSink { uiView.renderer?.detachCAMetal(sink) }
        else { uiView.renderer?.detach(uiView.displayLayer) }
    }
}

final class DisplayView: UIView {
    override class var layerClass: AnyClass { AVSampleBufferDisplayLayer.self }

    var displayLayer: AVSampleBufferDisplayLayer { layer as! AVSampleBufferDisplayLayer }
    /// `-metal`: render through libwebrtc's Metal view instead of the sample
    /// buffer layer, to A/B the Catalyst display path.
    private(set) var metalView: RTCMTLVideoView?
    /// `-cametal`: custom CAMetalLayer sink with display-sync control.
    private(set) var caMetalSink: CAMetalVideoSink?
    private var metalHost: MetalHostView?
    weak var renderer: LowLatencyVideoRenderer?
    private var displayLink: CADisplayLink?
    private let upscaling: Bool
    #if targetEnvironment(macCatalyst)
    private var macScreenNumber: NSNumber?
    private var nextMacScreenCheck: CFTimeInterval = 0
    #endif

    init(upscaling: Bool, interpolation: VideoFrameInterpolation.Backend?) {
        self.upscaling = upscaling
        super.init(frame: .zero)
        backgroundColor = .black
        displayLayer.videoGravity = .resizeAspect
        displayLayer.preventsDisplaySleepDuringVideoPlayback = true
        let args = ProcessInfo.processInfo.arguments
        let backend = interpolation ?? (args.contains("-frameInterpolation") ? .videoToolbox : nil)
        if backend != nil || args.contains("-cametal") {
            let host = MetalHostView(frame: bounds)
            let defaults = UserDefaults.standard
            let vsyncOn = defaults.object(forKey: "vsyncOn") == nil
                ? true : defaults.bool(forKey: "vsyncOn")
            if let sink = CAMetalVideoSink(layer: host.metalLayer, displaySync: vsyncOn && !args.contains("-vsyncOff"),
                                           interpolation: backend, upscaling: upscaling) {
                host.autoresizingMask = [.flexibleWidth, .flexibleHeight]
                addSubview(host)
                metalHost = host
                caMetalSink = sink
            }
        } else if !upscaling, args.contains("-metal") {
            let metal = RTCMTLVideoView(frame: bounds)
            metal.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            // The internal MTKView defaults to aspect-fill (cropped zoom);
            // videoContentMode is the only knob that reaches it.
            metal.videoContentMode = .scaleAspectFit
            addSubview(metal)
            metalView = metal
        }
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopDisplayLink()
        } else {
            updateDisplaySize()
            startDisplayLink()
        }
    }

    deinit {
        displayLink?.invalidate()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        displayLayer.frame = bounds
        updateDisplaySize()
        if let host = metalHost {
            let scale = window?.screen.nativeScale ?? 2
            caMetalSink?.setDrawableSize(CGSize(width: host.bounds.width * scale,
                                                height: host.bounds.height * scale))
        }
    }

    private func updateDisplaySize() {
        guard upscaling else { return }
        let scale = window?.screen.nativeScale ?? contentScaleFactor
        renderer?.setDisplaySize(CGSize(width: bounds.width * scale, height: bounds.height * scale))
    }

    private func startDisplayLink() {
        guard displayLink == nil else { return }
        let selector = #selector(displayTick(_:))
        var sceneLink: CADisplayLink?
        if caMetalSink?.interpolation != nil {
            #if targetEnvironment(macCatalyst)
            sceneLink = MacDisplayClock.make(target: self, selector: selector)
            if sceneLink != nil {
                macScreenNumber = MacDisplayClock.screenNumber
                LabLog.write("frame interpolation using AppKit display clock")
            }
            #endif
            if sceneLink == nil, let scene = window?.windowScene {
                if #available(iOS 27.0, *) {
                    sceneLink = scene.displayLink(target: self, selector: selector)
                } else {
                    sceneLink = scene.screen.displayLink(withTarget: self, selector: selector)
                }
            }
        }
        let link = sceneLink ?? CADisplayLink(target: self, selector: selector)
        link.preferredFrameRateRange = frameRateRange()
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    private var linkFps = 0.0

    private func frameRateRange() -> CAFrameRateRange {
        let fps = renderer?.displayFps ?? Double(pw_xbox_fps())
        linkFps = fps
        if caMetalSink?.interpolation != nil {
            // Ask for faster callbacks without requiring a ProMotion display.
            // Catalyst can report 60 as the screen maximum on a 120 Hz panel.
            let preferred = max(Float(fps), 120)
            LabLog.write("frame interpolation display link requests up to \(Int(preferred)) Hz")
            return CAFrameRateRange(minimum: Float(fps), maximum: preferred, preferred: preferred)
        }
        return CAFrameRateRange(minimum: Float(fps), maximum: Float(fps), preferred: Float(fps))
    }

    private func stopDisplayLink() {
        renderer?.clearPending()
        #if targetEnvironment(macCatalyst)
        macScreenNumber = nil
        nextMacScreenCheck = 0
        #endif
        displayLink?.invalidate()
        displayLink = nil
        tickCount = 0
        tickIntervalSum = 0
        tickWindowStart = 0
    }

    private var tickCount = 0
    private var tickIntervalSum: CFTimeInterval = 0
    private var tickWindowStart: CFTimeInterval = 0

    @objc private func displayTick(_ link: CADisplayLink) {
        #if targetEnvironment(macCatalyst)
        // A Catalyst view may attach before its native window appears.
        // The drawable's window can also move to another physical screen.
        if caMetalSink?.interpolation != nil, link.timestamp >= nextMacScreenCheck {
            nextMacScreenCheck = link.timestamp + 0.5
            if let screen = MacDisplayClock.screenNumber, screen != macScreenNumber,
               let native = MacDisplayClock.make(target: self, selector: #selector(displayTick(_:))) {
                link.invalidate()
                native.preferredFrameRateRange = frameRateRange()
                native.add(to: .main, forMode: .common)
                displayLink = native
                macScreenNumber = screen
                LabLog.write("frame interpolation using AppKit display clock")
                return
            }
        }
        #endif
        if renderer?.displayFps != linkFps { link.preferredFrameRateRange = frameRateRange() }
        renderer?.displayTick(link)
        // Logs the display's frame interval every 5 s. It comes from the
        // link's own timestamps, so a busy main thread does not skew it.
        tickCount += 1
        tickIntervalSum += link.targetTimestamp - link.timestamp
        if tickWindowStart == 0 { tickWindowStart = link.timestamp }
        if link.timestamp - tickWindowStart >= 5 {
            let interval = tickIntervalSum / Double(tickCount)
            LabLog.write(String(format: "display %.1f Hz (frame %.2f ms)", 1 / interval, interval * 1000))
            tickCount = 0
            tickIntervalSum = 0
            tickWindowStart = link.timestamp
        }
    }
}

final class MetalHostView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }
    var metalLayer: CAMetalLayer { layer as! CAMetalLayer }
}

#if targetEnvironment(macCatalyst)
@MainActor
enum MacDisplayClock {
    private static let provider: NSObject? = {
        guard let url = Bundle.main.builtInPlugInsURL?.appendingPathComponent("PlaywakeMacDisplayClock.bundle"),
              let bundle = Bundle(url: url) else { return nil }
        do { try bundle.loadAndReturnError() } catch {
            LabLog.write("frame interpolation AppKit clock: \(error)")
            return nil
        }
        guard let type = bundle.principalClass as? NSObject.Type else { return nil }
        return type.init()
    }()

    static func make(target: AnyObject, selector: Selector) -> CADisplayLink? {
        provider?.perform(NSSelectorFromString("displayLinkForTarget:selectorName:"),
                          with: target, with: NSStringFromSelector(selector))?.takeUnretainedValue() as? CADisplayLink
    }

    static var screenNumber: NSNumber? {
        provider?.perform(NSSelectorFromString("screenNumber"))?.takeUnretainedValue() as? NSNumber
    }

    static var maximumFramesPerSecond: Double? {
        let value = provider?.perform(NSSelectorFromString("maximumFramesPerSecond"))?.takeUnretainedValue() as? NSNumber
        return value?.doubleValue
    }
}
#endif
