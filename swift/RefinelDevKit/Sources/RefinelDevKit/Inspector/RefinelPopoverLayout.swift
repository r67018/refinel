import CoreGraphics
import Foundation

public struct RefinelPopoverPlacement: Equatable, Sendable {
    public let origin: CGPoint
    public let size: CGSize
    public let clampedDragOffset: CGSize

    public init(origin: CGPoint, size: CGSize, clampedDragOffset: CGSize) {
        self.origin = origin
        self.size = size
        self.clampedDragOffset = clampedDragOffset
    }
}

public enum RefinelPopoverLayout {
    public static let defaultWidth: CGFloat = 336
    public static let defaultMaxHeight: CGFloat = 520
    public static let defaultSpacing: CGFloat = 12
    public static let defaultMargin: CGFloat = 12

    public static func popoverSize(
        canvasSize: CGSize,
        preferredWidth: CGFloat = defaultWidth,
        maxHeight: CGFloat = defaultMaxHeight,
        margin: CGFloat = defaultMargin,
        topMargin: CGFloat? = nil
    ) -> CGSize {
        let effectiveTopMargin = topMargin ?? margin
        let maxAvailableWidth = max(220, canvasSize.width - margin * 2)
        let width = min(preferredWidth, maxAvailableWidth)
        let maxAvailableHeight = max(180, canvasSize.height - effectiveTopMargin - margin)
        let height = min(maxHeight, maxAvailableHeight)
        return CGSize(width: width, height: height)
    }

    public static func placement(
        anchorFrame: CGRect?,
        canvasSize: CGSize,
        popoverSize: CGSize,
        dragOffset: CGSize = .zero,
        spacing: CGFloat = defaultSpacing,
        margin: CGFloat = defaultMargin,
        topMargin: CGFloat? = nil
    ) -> RefinelPopoverPlacement {
        let effectiveTopMargin = topMargin ?? margin
        let minX = margin
        let maxX = max(minX, canvasSize.width - popoverSize.width - margin)
        let minY = effectiveTopMargin
        let maxY = max(minY, canvasSize.height - popoverSize.height - margin)

        let baseX: CGFloat
        if let frame = anchorFrame, frame.width > 0 {
            let rightX = frame.maxX + spacing
            let leftX = frame.minX - popoverSize.width - spacing
            if rightX + popoverSize.width <= canvasSize.width - margin {
                baseX = rightX
            } else if leftX >= margin {
                baseX = leftX
            } else {
                let spaceOnLeft = frame.minX
                let spaceOnRight = canvasSize.width - frame.maxX
                baseX = spaceOnLeft > spaceOnRight ? minX : maxX
            }
        } else {
            baseX = maxX
        }

        let baseY: CGFloat
        if let frame = anchorFrame, frame.height > 0 {
            let centeredY = frame.midY - popoverSize.height * 0.5
            baseY = min(max(centeredY, minY), maxY)
        } else {
            baseY = minY
        }

        let finalX = min(max(baseX + dragOffset.width, minX), maxX)
        let finalY = min(max(baseY + dragOffset.height, minY), maxY)
        let clampedOffset = CGSize(width: finalX - baseX, height: finalY - baseY)

        return RefinelPopoverPlacement(
            origin: CGPoint(x: finalX, y: finalY),
            size: popoverSize,
            clampedDragOffset: clampedOffset
        )
    }
}
