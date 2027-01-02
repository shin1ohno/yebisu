import BellKit
import SwiftUI
import UIKit

/// Selects text of a terminal by its cells, as terminals do: a long press takes
/// the word under it and goes on with the finger, handles then move either end,
/// and a tap beside the selection clears it. Points are those of the rows, so
/// handles stay with the text while it is scrolled or zoomed.
///
/// SwiftUI's own selection would work on text that is laid out off the cells. The
/// rules are `TermSelection` and `TermHandles` of BellKit.
struct TermSelecting: ViewModifier {
    let screen: TermScreen
    let cell: CGSize
    @Binding var selection: TermSelection?
    /// The word a long press began on, which its drag extends.
    @State private var pressed: TermSelection?
    /// The handle the finger holds.
    @State private var held: TermHandleDrag?
    /// Where the finger took a handle, until it moves too far for a tap.
    @State private var grabbed: CGPoint?
    /// Where the menu shows in the rows, and how many times it has.
    @State private var menuAt: CGPoint?
    @State private var menuShows = 0

    func body(content: Content) -> some View {
        content
            .contentShape(Rectangle())
            .gesture(TermLongPress { state, point in press(state, at: point) })
            // Only with a selection, so that a double tap otherwise zooms.
            .gesture(SpatialTapGesture().onEnded { tap(at: $0.location) }, including: selection == nil ? .subviews : .all)
            // Over the rows and their gestures: a handle takes its touch at once,
            // so dragging it neither selects nor scrolls.
            .overlay(alignment: .topLeading) {
                if let selection {
                    let handles = TermHandles(selection, cell: cell)
                    TermHandleShape(handles: handles)
                        .fill(Color.accentColor)
                        .overlay { TermHandleGrip(handles: handles) { state, point in drag(state, at: point) } }
                        .accessibilityHidden(true)
                }
            }
            .background {
                TermMenu(
                    at: selection == nil ? nil : menuAt, shows: menuShows,
                    clear: selection.map { TermHandles($0, cell: cell).bounds } ?? .null
                ) {
                    if let selection { UIPasteboard.general.string = screen.text(selection) }
                    selection = nil
                } selectAll: {
                    selection = screen.everything
                    menuShows += 1
                }
                .accessibilityHidden(true)
            }
            // Output that scrolls the selected text takes the selection along;
            // output that changes the text ends it, so that nobody copies
            // something else.
            .onChange(of: screen) { old, new in follow(from: old, to: new) }
    }

    private func follow(from old: TermScreen, to new: TermScreen) {
        guard let selection else { return }
        guard let followed = new.following(selection, from: old) else {
            self.selection = nil
            pressed = nil
            held = nil
            return
        }
        let move = followed.anchor.row - selection.anchor.row
        guard move != 0 else { return }
        self.selection = followed
        pressed = pressed?.moved(rows: move)
        held?.fixed.row += move
        if menuAt != nil { showMenu(at: TermHandles(followed, cell: cell).menu) }
    }

    private func press(_ state: UIGestureRecognizer.State, at point: CGPoint) {
        let at = TermSelection.Position(at: point, cell: cell)
        switch state {
        case .began:
            pressed = screen.whole(screen.word(at: at))
            selection = pressed
            menuAt = nil
        case .changed:
            guard let pressed else { return }
            selection = screen.extending(pressed, to: at)
        case .ended:
            if let selection { showMenu(at: TermHandles(selection, cell: cell).menu) }
        default:
            break
        }
    }

    /// A handle follows the finger cell by cell. A touch that stays where it is
    /// and lifts off beside the handle was a tap on the cells under its target.
    private func drag(_ state: UIGestureRecognizer.State, at point: CGPoint) {
        switch state {
        case .began:
            held = selection.flatMap { TermHandleDrag(TermHandles($0, cell: cell), at: point) }
            grabbed = point
            menuAt = nil
        case .changed:
            guard let held else { return }
            selection = held.selection(at: point, cell: cell, in: screen)
            if let grabbed, !TermHandles.isTap(from: grabbed, to: point) { self.grabbed = nil }
        case .ended, .cancelled:
            let isBeside = selection.map { !TermHandles($0, cell: cell).isOnHandle(at: point) } ?? false
            let isTap = state == .ended && grabbed != nil && isBeside
            held = nil
            grabbed = nil
            if isTap {
                tap(at: point)
            } else if let selection {
                showMenu(at: TermHandles(selection, cell: cell).menu)
            }
        default:
            break
        }
    }

    private func tap(at point: CGPoint) {
        guard let selection else { return }
        if screen.highlights(selection, at: TermSelection.Position(at: point, cell: cell)) {
            showMenu(at: point)
        } else {
            self.selection = nil
        }
    }

    private func showMenu(at point: CGPoint) {
        menuAt = point
        menuShows += 1
    }
}

/// A long press and the drag after it. SwiftUI's own does not say where the
/// finger is.
private struct TermLongPress: UIGestureRecognizerRepresentable {
    /// The phase, and the finger's place in the rows.
    let changed: (UIGestureRecognizer.State, CGPoint) -> Void

    func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
        let recognizer = UILongPressGestureRecognizer()
        recognizer.minimumPressDuration = 0.4
        return recognizer
    }

    func handleUIGestureRecognizerAction(_ recognizer: UILongPressGestureRecognizer, context: Context) {
        changed(recognizer.state, context.converter.localLocation)
    }
}

/// A bar and a knob at each end of a selection.
private struct TermHandleShape: Shape {
    let handles: TermHandles

    func path(in rect: CGRect) -> Path {
        var path = Path()
        for end in [TermSelection.End.start, .end] {
            path.addRect(handles.bar(end).insetBy(dx: -1, dy: 0))
            path.addEllipse(in: handles.knob(end))
        }
        return path
    }
}

/// Where the handles take a touch: a fingertip around each. A UIKit view decides
/// that by itself; SwiftUI would test only what is drawn.
private struct TermHandleGrip: UIViewRepresentable {
    let handles: TermHandles
    let changed: (UIGestureRecognizer.State, CGPoint) -> Void

    func makeUIView(context: Context) -> TermHandleGripView {
        let view = TermHandleGripView()
        let recognizer = UILongPressGestureRecognizer(target: view, action: #selector(TermHandleGripView.pressed))
        recognizer.minimumPressDuration = 0
        view.addGestureRecognizer(recognizer)
        return view
    }

    func updateUIView(_ view: TermHandleGripView, context: Context) {
        view.handles = handles
        view.changed = changed
    }
}

private final class TermHandleGripView: UIView {
    var handles: TermHandles?
    var changed: (UIGestureRecognizer.State, CGPoint) -> Void = { _, _ in }

    /// Anywhere else the touch belongs to the rows.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        handles?.end(at: point) != nil
    }

    @objc func pressed(_ recognizer: UILongPressGestureRecognizer) {
        changed(recognizer.state, recognizer.location(in: self))
    }
}

/// The copy menu at a selection.
private struct TermMenu: UIViewRepresentable {
    /// Where to show it, in this view. None hides it, and each new count shows it
    /// again.
    let at: CGPoint?
    let shows: Int
    /// The selection and its handles, which it must not cover.
    let clear: CGRect
    let copy: () -> Void
    let selectAll: () -> Void

    func makeUIView(context: Context) -> TermMenuView { TermMenuView() }

    func updateUIView(_ view: TermMenuView, context: Context) {
        view.copyText = copy
        view.selectEverything = selectAll
        view.clear = clear
        guard let at else { return view.dismiss() }
        guard view.shown != shows else { return }
        view.shown = shows
        view.present(at: at)
    }
}

private final class TermMenuView: UIView, @MainActor UIEditMenuInteractionDelegate {
    /// Set at each update, so that a menu on the display copies the present text.
    var copyText: () -> Void = {}
    var selectEverything: () -> Void = {}
    var shown = 0
    var clear = CGRect.null
    private lazy var interaction = UIEditMenuInteraction(delegate: self)

    func present(at point: CGPoint) {
        if interaction.view == nil { addInteraction(interaction) }
        interaction.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: point))
    }

    func dismiss() {
        if interaction.view != nil { interaction.dismissMenu() }
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
        suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        UIMenu(children: [
            UIAction(title: Strings.copy, image: UIImage(systemName: "doc.on.doc")) { [weak self] _ in self?.copyText() },
            UIAction(title: Strings.selectAll, image: UIImage(systemName: "selection.pin.in.out")) { [weak self] _ in
                self?.selectEverything()
            },
        ])
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration
    ) -> CGRect {
        clear.isNull ? CGRect(origin: configuration.sourcePoint, size: .zero) : clear
    }
}
