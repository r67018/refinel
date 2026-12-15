#if os(macOS)
import SwiftUI

#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

/// Side-by-side live comparison workspace for AI-proposed UI variants.
/// Every variant renders interactively using `RefinelNodeRenderer`, syncing shared state across columns.
public struct RefinelComparisonView: View {
    public let client: RefinelDevClient

    public init(client: RefinelDevClient) {
        self.client = client
    }

    private var surfaceBackground: Color {
        #if canImport(AppKit)
        Color(nsColor: .windowBackgroundColor)
        #elseif canImport(UIKit)
        Color(uiColor: .secondarySystemGroupedBackground)
        #else
        Color.white
        #endif
    }

    public var body: some View {
        GeometryReader { geometry in
            let horizontalPadding: CGFloat = 20
            let columnSpacing: CGFloat = 16
            let count = max(1, client.variants.count)
            let availableWidth = max(300, geometry.size.width - horizontalPadding * 2 - columnSpacing * CGFloat(count - 1))
            let columnWidth = max(300, availableWidth / CGFloat(count))
            let columnHeight = max(320, geometry.size.height - 84)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(alignment: .top, spacing: columnSpacing) {
                    ForEach(client.variants) { variant in
                        variantColumn(variant: variant)
                            .frame(width: columnWidth, height: columnHeight)
                            .id(variant.id)
                            .transition(RefinelMotion.comparisonTransition)
                    }
                }
                .animation(RefinelMotion.comparisonSpring, value: client.variants.map(\.id))
                .padding(.horizontal, horizontalPadding)
                .padding(.top, 64)
                .padding(.bottom, 20)
            }
        }
        .background(Color.primary.opacity(0.04))
    }

    private func variantColumn(variant: VariantSnapshot) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text(variant.title)
                    .font(.headline)
                    .foregroundStyle(.primary)
                    .lineLimit(1)

                Spacer(minLength: 8)

                Button {
                    client.adoptVariant(variantId: variant.id)
                } label: {
                    Text("採用")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 6)
                        .background(Color.accentColor, in: Capsule())
                        .shadow(color: Color.black.opacity(0.10), radius: 3, y: 1)
                }
                .buttonStyle(RefinelSpringButtonStyle(shape: Capsule(), isAccent: true))
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            RefinelNodeRenderer(
                node: variant.snapshot.tree,
                client: client,
                isRoot: true,
                allowEditing: false,
                applyPreviewOverrides: false,
                onInvokeAction: { action, args in
                    client.invokeVariantAction(variantId: variant.id, action: action, args: args)
                },
                onSetState: { name, value in
                    client.setVariantState(variantId: variant.id, name: name, value: value)
                }
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
        }
        .background(surfaceBackground, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .shadow(color: Color.black.opacity(0.05), radius: 2, y: 1)
        .shadow(color: Color.black.opacity(0.09), radius: 16, y: 6)
    }
}
#endif
