import Foundation

#if os(iOS)
import ObjectiveC.runtime
import UIKit
#endif

#if os(macOS)
import AppKit
#endif

private func oo_notify_app_activity_changed() {
    typealias Fn = @convention(c) () -> Void
    guard let sym = dlsym(dlopen(nil, RTLD_LAZY), "oo_notify_app_activity_changed") else { return }
    unsafeBitCast(sym, to: Fn.self)()
}

private func oo_notify_deep_link_changed() {
    typealias Fn = @convention(c) () -> Void
    guard let sym = dlsym(dlopen(nil, RTLD_LAZY), "oo_notify_deep_link_changed") else { return }
    unsafeBitCast(sym, to: Fn.self)()
}

/// Stores the pending deep link URL received by the app via URL scheme.
/// Thread-safe via serial queue.
@objc(DeepLinkPlugin)
public class DeepLinkPlugin: NSObject {
    private static let lock = NSLock()
    private static nonisolated(unsafe) var pendingUrlValue: String = ""

    #if os(iOS)
    private static let hooksInstalled: Void = {
        DeepLinkRuntime.installHooks()
    }()
    #endif

    #if os(iOS) || os(macOS)
    nonisolated(unsafe) private static var lifecycleObserverToken: NSObjectProtocol?
    private static let lifecycleObserverInstalled: Void = {
        installLifecycleObserver()
    }()
    #endif

    @objc public override init() {
        super.init()
        #if os(iOS)
        Self.installHooksIfNeeded()
        #endif
        #if os(iOS) || os(macOS)
        Self.installLifecycleObserverIfNeeded()
        #endif
    }

    /// Called by the app delegate when a URL opens the app.
    @objc public class func setPendingUrl(_ url: String) {
        guard !url.isEmpty else {
            return
        }
        NSLog("DeepLinkPlugin.setPendingUrl %@", url)
        lock.lock()
        pendingUrlValue = url
        lock.unlock()
        oo_notify_deep_link_changed()
    }

    /// Returns the pending URL (or empty string if none), then clears it.
    @objc(pendingUrl)
    public func pendingUrl() -> String {
        #if os(iOS)
        Self.installHooksIfNeeded()
        #endif
        DeepLinkPlugin.lock.lock()
        let url = DeepLinkPlugin.pendingUrlValue
        DeepLinkPlugin.pendingUrlValue = ""
        DeepLinkPlugin.lock.unlock()
        return url
    }

    #if os(iOS)
    private class func installHooksIfNeeded() {
        _ = hooksInstalled
    }
    #endif

    #if os(iOS) || os(macOS)
    private class func installLifecycleObserverIfNeeded() {
        _ = lifecycleObserverInstalled
    }

    private class func installLifecycleObserver() {
        #if os(iOS)
        lifecycleObserverToken = NotificationCenter.default.addObserver(
            forName: UIApplication.didBecomeActiveNotification,
            object: nil,
            queue: nil
        ) { _ in
            oo_notify_app_activity_changed()
        }
        #elseif os(macOS)
        lifecycleObserverToken = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: nil
        ) { _ in
            oo_notify_app_activity_changed()
        }
        #endif
    }
    #endif
}

#if os(iOS)
private enum DeepLinkRuntime {
    fileprivate static let applicationOpenURLSelector = NSSelectorFromString("application:openURL:options:")
    fileprivate static let applicationOpenURLAlias = NSSelectorFromString("oo_original_application:openURL:options:")
    fileprivate static let applicationContinueSelector = NSSelectorFromString("application:continueUserActivity:restorationHandler:")
    fileprivate static let applicationContinueAlias = NSSelectorFromString("oo_original_application:continueUserActivity:restorationHandler:")
    fileprivate static let sceneOpenURLSelector = NSSelectorFromString("scene:openURLContexts:")
    fileprivate static let sceneOpenURLAlias = NSSelectorFromString("oo_original_scene:openURLContexts:")
    fileprivate static let sceneWillConnectSelector = NSSelectorFromString("scene:willConnectToSession:options:")
    fileprivate static let sceneWillConnectAlias = NSSelectorFromString("oo_original_scene:willConnectToSession:options:")

    static func installHooks() {
        var hookCount = 0
        for targetClass in runtimeClasses() {
            let before = hookCount
            if swizzle(
                on: targetClass,
                original: applicationOpenURLSelector,
                alias: applicationOpenURLAlias,
                implementation: unsafeBitCast(applicationOpenURLHook, to: IMP.self)
            ) { hookCount += 1 }
            if swizzle(
                on: targetClass,
                original: applicationContinueSelector,
                alias: applicationContinueAlias,
                implementation: unsafeBitCast(applicationContinueHook, to: IMP.self)
            ) { hookCount += 1 }
            if swizzle(
                on: targetClass,
                original: sceneOpenURLSelector,
                alias: sceneOpenURLAlias,
                implementation: unsafeBitCast(sceneOpenURLHook, to: IMP.self)
            ) { hookCount += 1 }
            if swizzle(
                on: targetClass,
                original: sceneWillConnectSelector,
                alias: sceneWillConnectAlias,
                implementation: unsafeBitCast(sceneWillConnectHook, to: IMP.self)
            ) { hookCount += 1 }
            if hookCount != before {
                NSLog("DeepLinkRuntime hooked %@", NSStringFromClass(targetClass))
            }
        }
        NSLog("DeepLinkRuntime installed %d hooks", hookCount)
    }

    private static func runtimeClasses() -> [AnyClass] {
        let count = objc_getClassList(nil, 0)
        guard count > 0 else {
            return []
        }
        let buffer = UnsafeMutablePointer<AnyClass?>.allocate(capacity: Int(count))
        defer { buffer.deallocate() }
        let autoreleasingBuffer = AutoreleasingUnsafeMutablePointer<AnyClass>(buffer)
        let actualCount = objc_getClassList(autoreleasingBuffer, count)
        return (0..<Int(actualCount)).compactMap { index in
            buffer[index]
        }
    }

    private static func swizzle(on targetClass: AnyClass, original: Selector, alias: Selector, implementation: IMP) -> Bool {
        guard let originalMethod = class_getInstanceMethod(targetClass, original) else {
            return false
        }
        let typeEncoding = method_getTypeEncoding(originalMethod)
        if class_getInstanceMethod(targetClass, alias) == nil {
            class_addMethod(targetClass, alias, method_getImplementation(originalMethod), typeEncoding)
        }
        class_replaceMethod(targetClass, original, implementation, typeEncoding)
        return true
    }
}

private typealias ApplicationOpenURLHook = @convention(c) (
    AnyObject,
    Selector,
    UIApplication,
    NSURL,
    NSDictionary
) -> Bool

private let applicationOpenURLHook: ApplicationOpenURLHook = { this, _, application, url, options in
    NSLog("DeepLinkRuntime applicationOpenURLHook fired")
    DeepLinkPlugin.setPendingUrl(url.absoluteString ?? "")
    if this.responds(to: DeepLinkRuntime.applicationOpenURLAlias) {
        let original = unsafeBitCast(this.method(for: DeepLinkRuntime.applicationOpenURLAlias), to: ApplicationOpenURLHook.self)
        return original(this, DeepLinkRuntime.applicationOpenURLAlias, application, url, options)
    }
    return true
}

private typealias ApplicationContinueHook = @convention(c) (
    AnyObject,
    Selector,
    UIApplication,
    NSUserActivity,
    AnyObject?
) -> Bool

private let applicationContinueHook: ApplicationContinueHook = { this, _, application, userActivity, restorationHandler in
    NSLog("DeepLinkRuntime applicationContinueHook fired")
    if let url = userActivity.webpageURL {
        DeepLinkPlugin.setPendingUrl(url.absoluteString)
    }
    if this.responds(to: DeepLinkRuntime.applicationContinueAlias) {
        let original = unsafeBitCast(this.method(for: DeepLinkRuntime.applicationContinueAlias), to: ApplicationContinueHook.self)
        return original(this, DeepLinkRuntime.applicationContinueAlias, application, userActivity, restorationHandler)
    }
    return userActivity.webpageURL != nil
}

private func firstURLString(from urlContexts: NSSet) -> String? {
    for case let context as NSObject in urlContexts {
        if let url = context.value(forKey: "URL") as? NSURL ?? context.value(forKey: "url") as? NSURL {
            return url.absoluteString
        }
    }
    return nil
}

private func connectionOptionURLString(_ options: NSObject) -> String? {
    if let urlContexts = options.value(forKey: "URLContexts") as? NSSet ?? options.value(forKey: "urlContexts") as? NSSet {
        return firstURLString(from: urlContexts)
    }
    return nil
}

private typealias SceneOpenURLHook = @convention(c) (
    AnyObject,
    Selector,
    NSObject,
    NSSet
) -> Void

private let sceneOpenURLHook: SceneOpenURLHook = { this, _, scene, urlContexts in
    let _ = scene
    NSLog("DeepLinkRuntime sceneOpenURLHook fired")
    if let url = firstURLString(from: urlContexts) {
        DeepLinkPlugin.setPendingUrl(url)
    } else {
        NSLog("DeepLinkRuntime sceneOpenURLHook had no URL")
    }
    if this.responds(to: DeepLinkRuntime.sceneOpenURLAlias) {
        let original = unsafeBitCast(this.method(for: DeepLinkRuntime.sceneOpenURLAlias), to: SceneOpenURLHook.self)
        original(this, DeepLinkRuntime.sceneOpenURLAlias, scene, urlContexts)
    }
}

private typealias SceneWillConnectHook = @convention(c) (
    AnyObject,
    Selector,
    NSObject,
    NSObject,
    NSObject
) -> Void

private let sceneWillConnectHook: SceneWillConnectHook = { this, _, scene, session, options in
    let _ = session
    NSLog("DeepLinkRuntime sceneWillConnectHook fired")
    if let url = connectionOptionURLString(options) {
        DeepLinkPlugin.setPendingUrl(url)
    } else {
        NSLog("DeepLinkRuntime sceneWillConnectHook had no URL")
    }
    if this.responds(to: DeepLinkRuntime.sceneWillConnectAlias) {
        let original = unsafeBitCast(this.method(for: DeepLinkRuntime.sceneWillConnectAlias), to: SceneWillConnectHook.self)
        original(this, DeepLinkRuntime.sceneWillConnectAlias, scene, session, options)
    }
}
#endif
