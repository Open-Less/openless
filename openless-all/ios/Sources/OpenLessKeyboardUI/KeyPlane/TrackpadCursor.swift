import CoreGraphics
import Foundation

/// Space-key trackpad cursor. Speed sampling with a non-linear gain curve and
/// continuous edge scrolling, following the anomalyco/hex approach.
public final class TrackpadCursor {
    public var maxGain: CGFloat = 4
    public var edgeZone: CGFloat = 40
    public var edgeInterval: TimeInterval = 0.1
    /// Speed (pt/s) at which the gain curve reaches maxGain.
    public var referenceSpeed: CGFloat = 900

    private var residual: CGFloat = 0
    private var edgeTimer: Timer?
    private var edgeDirection = 0

    public init() {}

    /// Converts a drag delta into a whole-character cursor offset.
    public func offset(for delta: CGPoint, elapsed: TimeInterval) -> Int {
        let speed = elapsed > 0 ? abs(delta.x) / CGFloat(elapsed) : 0
        let normalized = min(1, speed / referenceSpeed)
        let gain = 1 + (maxGain - 1) * normalized * normalized
        residual += delta.x * gain
        let whole = Int(residual)
        residual -= CGFloat(whole)
        return whole
    }

    /// Starts or stops continuous scrolling while the finger rests in an edge zone.
    public func updateEdge(position: CGPoint, bounds: CGRect, onScroll: @escaping (Int) -> Void) {
        let direction: Int
        if position.x <= bounds.minX + edgeZone { direction = -1 }
        else if position.x >= bounds.maxX - edgeZone { direction = 1 }
        else { direction = 0 }

        guard direction != edgeDirection else { return }
        edgeDirection = direction
        edgeTimer?.invalidate()
        edgeTimer = nil
        guard direction != 0 else { return }
        edgeTimer = Timer.scheduledTimer(withTimeInterval: edgeInterval, repeats: true) { _ in
            onScroll(direction)
        }
    }

    public func reset() {
        residual = 0
        edgeDirection = 0
        edgeTimer?.invalidate()
        edgeTimer = nil
    }
}
