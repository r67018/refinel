import SwiftUI

public struct HomeView: View {
    @State private var count: Int = 0
    @State private var copied: Bool = false
    @State private var memo: String = ""

    public init() {}

    public var body: some View {
        VStack(alignment: .center, spacing: FixirTokens.spaceMd) {
            Text("Count: \(count)")
                .font(.system(size: 42, weight: .medium, design: .rounded))
                .foregroundStyle(FixirTokens.colorText)
                .id("title")
            TextField("Type here", text: $memo)
                .textFieldStyle(.plain)
                .font(.system(size: 16, weight: .medium, design: .default))
                .foregroundStyle(FixirTokens.colorText)
                .padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))
                .clipShape(RoundedRectangle(cornerRadius: 0, style: .continuous))
                .id("memo_input")
            Group {
                if copied {
                    ZStack(alignment: .center) {
                        Text("Copied")
                            .font(.system(size: 14, weight: .regular, design: .default))
                            .foregroundStyle(FixirTokens.colorText)
                            .id("badge_text")
                    }
                    .padding(FixirTokens.spaceSm)
                    .background(FixirTokens.colorSurface)
                    .clipShape(RoundedRectangle(cornerRadius: FixirTokens.radiusMd, style: .continuous))
                    .id("badge")
                } else {
                    ZStack(alignment: .center) {
                        EmptyView()
                    }
                    .padding(0)
                    .frame(height: 0)
                    .id("spacer")
                }
            }
            .id("copied_notice")
            HStack(alignment: .center, spacing: FixirTokens.spaceSm) {
                Button(action: {
                    increment()
                }) {
                    Text("+1")
                        .font(.system(size: 16, weight: .medium, design: .default))
                        .foregroundStyle(.primary)
                        .padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                        .background(FixirTokens.colorSurface)
                        .clipShape(RoundedRectangle(cornerRadius: FixirTokens.radiusMd, style: .continuous))
                }
                .buttonStyle(.plain)
                .id("inc_btn")
                Button(action: {
                    Task {
                        await copyCount()
                    }
                }) {
                    Text("Copy")
                        .font(.system(size: 16, weight: .medium, design: .default))
                        .foregroundStyle(FixirTokens.colorOnAccent)
                        .padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                        .background(FixirTokens.colorPrimary)
                        .clipShape(RoundedRectangle(cornerRadius: FixirTokens.radiusMd, style: .continuous))
                }
                .buttonStyle(.plain)
                .id("copy_btn")
            }
            .padding(0)
            .id("buttons")
        }
        .padding(FixirTokens.spaceLg)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(FixirTokens.colorBg)
        .id("home")
    }

    private func increment() {
        count = count + 1
        copied = false
    }

    @MainActor
    private func copyCount() async {
        await FixirClipboard.copy("\(count)")
        copied = true
    }
}
