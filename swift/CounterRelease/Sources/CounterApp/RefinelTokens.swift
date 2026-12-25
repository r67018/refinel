import SwiftUI
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

public enum RefinelTokens {
    public static func dynamicColor(light: String, dark: String) -> Color {
        #if canImport(UIKit)
        return Color(UIColor { traits in
            let hex = traits.userInterfaceStyle == .dark ? dark : light
            let rgba = parseHexRGBA(hex)
            return UIColor(red: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))
        })
        #elseif canImport(AppKit)
        return Color(NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? dark : light
            let rgba = parseHexRGBA(hex)
            return NSColor(srgbRed: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))
        })
        #else
        let rgba = parseHexRGBA(light)
        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)
        #endif
    }

    public static func hexColor(_ hex: String) -> Color {
        let rgba = parseHexRGBA(hex)
        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)
    }

    private static func parseHexRGBA(_ hex: String) -> (r: Double, g: Double, b: Double, a: Double) {
        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        var value: UInt64 = 0
        Scanner(string: cleaned).scanHexInt64(&value)
        if cleaned.count == 8 {
            return (
                r: Double((value >> 24) & 0xFF) / 255.0,
                g: Double((value >> 16) & 0xFF) / 255.0,
                b: Double((value >> 8) & 0xFF) / 255.0,
                a: Double(value & 0xFF) / 255.0
            )
        }
        return (
            r: Double((value >> 16) & 0xFF) / 255.0,
            g: Double((value >> 8) & 0xFF) / 255.0,
            b: Double(value & 0xFF) / 255.0,
            a: 1.0
        )
    }

    public static let colorBackground: Color = dynamicColor(light: "#F8FAFC", dark: "#0F172A")
    public static let colorSurface: Color = dynamicColor(light: "#FFFFFF", dark: "#1E293B")
    public static let colorText: Color = dynamicColor(light: "#0F172A", dark: "#F8FAFC")
    public static let colorPrimary: Color = dynamicColor(light: "#2563EB", dark: "#60A5FA")
    public static let colorOnAccent: Color = dynamicColor(light: "#FFFFFF", dark: "#0F172A")

    public static let spaceCompact: CGFloat = 8
    public static let spaceNormal: CGFloat = 16
    public static let spaceRelaxed: CGFloat = 24

    public static let radiusMedium: CGFloat = 10
}
