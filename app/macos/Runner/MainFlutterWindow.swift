import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  private var windowChannel: FlutterMethodChannel?

  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    let windowFrame = self.frame
    self.contentViewController = flutterViewController
    self.setFrame(windowFrame, display: true)

    RegisterGeneratedPlugins(registry: flutterViewController)
    let channel = FlutterMethodChannel(
      name: "io.github.asm2025.axon/window",
      binaryMessenger: flutterViewController.engine.binaryMessenger,
    )
    channel.setMethodCallHandler { [weak self] call, result in
      guard call.method == "setTitle" else {
        result(FlutterMethodNotImplemented)
        return
      }
      guard let title = call.arguments as? String else {
        result(
          FlutterError(
            code: "invalid_args",
            message: "setTitle expects a string",
            details: nil,
          )
        )
        return
      }
      self?.title = title
      result(nil)
    }
    windowChannel = channel
    self.title = "axon"

    super.awakeFromNib()
  }
}
