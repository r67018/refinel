import SwiftUI

public struct HomeView: View {
    @State private var count: Int = 0
    @State private var copied: Bool = false
    @State private var memo: String = ""

    public init() {}

    public var body: some View {
        VStack(alignment: .leading, spacing: RefinelTokens.spaceRelaxed) {
            VStack(alignment: .leading, spacing: RefinelTokens.spaceCompact) {
                Text("CURRENT COUNT")
                    .font(Font.custom("Futura", size: 12).weight(.bold))
                    .foregroundStyle(RefinelTokens.colorPrimary)
                    .id("subtitle")
                Text("\(count)")
                    .font(Font.custom("Helvetica Neue", size: 72).weight(.bold))
                    .foregroundStyle(RefinelTokens.colorText)
                    .id("title")
            }
            .padding(0)
            .id("header_group")
            ZStack(alignment: .topLeading) {
                TextField("Type a note...", text: $memo)
                    .textFieldStyle(.plain)
                    .font(Font.custom("Helvei", size: 16).weight(.semibold))
                    .foregroundStyle(RefinelTokens.colorText)
                    .padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))
                    .clipShape(RoundedRectangle(cornerRadius: 0, style: .continuous))
                    .id("memo_input")
            }
            .padding(RefinelTokens.spaceNormal)
            .frame(width: 215, alignment: .topLeading)
            .background(RefinelTokens.colorSurface)
            .clipShape(RoundedRectangle(cornerRadius: RefinelTokens.radiusMedium, style: .continuous))
            .id("input_card")
            Group {
                if copied {
                    ZStack(alignment: .topLeading) {
                        Text("Copied")
                            .font(.system(size: 14, weight: .bold, design: .default))
                            .foregroundStyle(RefinelTokens.colorPrimary)
                            .id("badge_text")
                    }
                    .padding(RefinelTokens.spaceCompact)
                    .background(RefinelTokens.colorSurface)
                    .clipShape(RoundedRectangle(cornerRadius: RefinelTokens.radiusMedium, style: .continuous))
                    .id("badge")
                } else {
                    ZStack(alignment: .topLeading) {
                        EmptyView()
                    }
                    .padding(0)
                    .frame(height: 0, alignment: .topLeading)
                    .id("spacer")
                }
            }
            .id("copied_notice")
            HStack(alignment: .center, spacing: RefinelTokens.spaceCompact) {
                Button(action: {
                    increment()
                }) {
                    Text("+1")
                        .font(.system(size: 16, weight: .medium, design: .default))
                        .foregroundStyle(RefinelTokens.colorBackground)
                        .padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                        .background(RefinelTokens.colorText)
                        .clipShape(RoundedRectangle(cornerRadius: RefinelTokens.radiusMedium, style: .continuous))
                }
                .buttonStyle(.plain)
                .id("inc_btn")
                Button(action: {
                    incrementFive()
                }) {
                    Text("+5")
                        .font(.system(size: 16, weight: .medium, design: .default))
                        .foregroundStyle(RefinelTokens.colorBackground)
                        .padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                        .background(RefinelTokens.colorText)
                        .clipShape(RoundedRectangle(cornerRadius: RefinelTokens.radiusMedium, style: .continuous))
                }
                .buttonStyle(.plain)
                .id("inc5_btn")
                Button(action: {
                    Task {
                        await copyCount()
                    }
                }) {
                    Text("Copy")
                        .font(.system(size: 16, weight: .medium, design: .default))
                        .foregroundStyle(RefinelTokens.colorOnAccent)
                        .padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                        .background(RefinelTokens.colorPrimary)
                        .clipShape(RoundedRectangle(cornerRadius: RefinelTokens.radiusMedium, style: .continuous))
                }
                .buttonStyle(.plain)
                .id("copy_btn")
            }
            .padding(0)
            .id("buttons")
        }
        .padding(RefinelTokens.spaceRelaxed)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(RefinelTokens.colorBackground)
        .id("home")
    }

    private func increment() {
        count = count + 1
        copied = false
    }

    private func incrementFive() {
        count = count + 5
        copied = false
    }

    @MainActor
    private func copyCount() async {
        await RefinelClipboard.copy("\(count)")
        copied = true
    }
}
