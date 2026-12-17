import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../motion.dart';

/// How far the first rows of an empty list slide down into place (dp).
const _emptyDrop = 32.0;

/// The [FlipBox] key of what follows a card's rows (its end, and anything
/// below it): never a row's.
enum FlipAfter { cardEnd }

/// One scroll view's rows that slide into place after a change (FLIP): each
/// [FlipBox] remembers its place, and when a change moves it, it is drawn at
/// its old place and slides to the new one.
///
/// A change is a new [ids] list (not an identical one). Its slides take
/// [Motion.appear] when a key is new in it, else [Motion.disappear] when one
/// left, else [Motion.reorder]. When a list with no rows gets some, its first
/// built rows slide down [_emptyDrop] into place. Places are tops in the
/// scroll view's content, so scrolling moves nothing; only rows that are built
/// have places, so a row that wasn't built simply appears.
///
/// A [FlipBox] whose key isn't in [ids] (what follows the rows, such as the
/// card's end) slides with them when a change moves it, but doesn't count as
/// a row that came or went, and doesn't drop in. When the list has no rows
/// before or after the change, it takes its new place at once, as the
/// empty-list text does.
///
/// While the list is covered by another route (its [TickerMode] is off) it
/// doesn't slide: the change waits, and plays when the list shows again.
/// Nothing slides while [enabled] is false (a drag) or with reduced motion.
class FlipScope extends StatefulWidget {
  const FlipScope({
    super.key,
    required this.ids,
    this.enabled = true,
    required this.child,
  });

  /// Every row's key in order, built or not.
  final List<Object> ids;
  final bool enabled;
  final Widget child;

  @override
  State<FlipScope> createState() => FlipScopeState();
}

class FlipScopeState extends State<FlipScope>
    with SingleTickerProviderStateMixin {
  /// Each built row's place, by key, as of the last frame it was drawn.
  final _pos = <Object, double>{};
  final _owner = <Object, RenderFlipBox>{};
  final _running = <RenderFlipBox>{};

  /// Rows that take their new place without a slide in the next change.
  final _jump = <Object>{};
  Ticker? _ticker;

  late Set<Object> _ids;

  /// A change not yet drawn on screen, and what came and went in it (or in
  /// all the changes since the list was last on screen).
  bool _pending = false, _added = false, _removed = false, _fromEmpty = false;

  /// The list had no rows before or after a change.
  bool _noRows = false;
  bool _resetScheduled = false;
  bool _visible = true;
  bool _animate = true;

  @override
  void initState() {
    super.initState();
    _ids = widget.ids.toSet();
  }

  @override
  void didUpdateWidget(FlipScope oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (identical(oldWidget.ids, widget.ids)) return;
    final prev = _ids;
    _ids = widget.ids.toSet();
    final added = _ids.any((id) => !prev.contains(id));
    _added |= added;
    _removed |= !added && prev.any((id) => !_ids.contains(id));
    _fromEmpty |= prev.isEmpty && _ids.isNotEmpty;
    _noRows |= prev.isEmpty || _ids.isEmpty;
    _pending = true;
  }

  /// [key]'s row takes its new place at once in the next change (where a drag
  /// dropped it).
  void jump(Object key) => _jump.add(key);

  @override
  void dispose() {
    _ticker?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    _visible = TickerMode.of(context);
    _animate = widget.enabled && !reduceMotion(context);
    if (!_animate && _running.isNotEmpty) {
      for (final b in _running) {
        b._stop();
      }
      _running.clear();
      _ticker?.stop();
    }
    return _FlipMarker(this, child: widget.child);
  }

  Duration get _timing => _added
      ? Motion.appear
      : _removed
      ? Motion.disappear
      : Motion.reorder;

  /// Called by [box] as it paints: records its place and starts its slide
  /// when a change moved it.
  void _place(RenderFlipBox box) {
    final now = SchedulerBinding.instance.currentFrameTimeStamp;
    final painted = box._offsetAt(now);
    if (!_visible) {
      // Covered: the change waits for the list to show.
      box._dy = painted;
      return;
    }
    if (_pending && !_resetScheduled) {
      _resetScheduled = true;
      // The change is drawn in this frame; after it, new places are just
      // places again (a row scrolled in, a layout change). Not before: the
      // list may be built visible a frame before it is drawn.
      SchedulerBinding.instance.addPostFrameCallback((_) {
        _resetScheduled = false;
        _pending = _added = _removed = _fromEmpty = _noRows = false;
        _jump.clear();
      });
    }
    final key = box.flipKey;
    final isRow = _ids.contains(key);
    final y = box._contentTop();
    final old = _pos[key];
    _pos[key] = y;
    _owner[key] = box;
    if (!_animate) {
      box._stop();
    } else if (_pending) {
      if (_jump.contains(key) || (!isRow && _noRows)) {
        box._stop();
      } else if (old == null) {
        if (_fromEmpty && isRow) {
          _start(box, -_emptyDrop, now, Motion.appear, clip: true);
        }
      } else if ((old - y).abs() >= 1) {
        _start(box, old + painted - y, now, _timing);
      }
    }
    box._dy = box._offsetAt(now);
  }

  void _start(
    RenderFlipBox box,
    double from,
    Duration now,
    Duration duration, {
    bool clip = false,
  }) {
    box
      .._from = from
      .._startAt = now
      .._duration = duration
      .._clip = clip;
    _running.add(box);
    final ticker = _ticker ??= createTicker(_tick);
    if (!ticker.isActive) ticker.start();
  }

  void _tick(Duration _) {
    final now = SchedulerBinding.instance.currentFrameTimeStamp;
    _running.removeWhere((b) {
      b.markNeedsPaint();
      return !b._slidingAt(now);
    });
    if (_running.isEmpty) _ticker?.stop();
  }

  void _detached(RenderFlipBox box) {
    _running.remove(box);
    if (identical(_owner[box.flipKey], box)) {
      _owner.remove(box.flipKey);
      _pos.remove(box.flipKey);
    }
  }
}

class _FlipMarker extends InheritedWidget {
  const _FlipMarker(this.state, {required super.child});

  final FlipScopeState state;

  @override
  bool updateShouldNotify(_FlipMarker old) => !identical(state, old.state);
}

/// A row of a [FlipScope]: drawn at its old place after a change moved it,
/// sliding to its new one. Give it the same [key] as [flipKey] in a lazy list
/// so its state follows the row.
class FlipBox extends SingleChildRenderObjectWidget {
  const FlipBox({super.key, required this.flipKey, required Widget child})
    : super(child: child);

  final Object flipKey;

  static FlipScopeState? _scope(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_FlipMarker>()?.state;

  @override
  RenderFlipBox createRenderObject(BuildContext context) =>
      RenderFlipBox(flipKey, _scope(context));

  @override
  void updateRenderObject(BuildContext context, RenderFlipBox renderObject) {
    renderObject
      ..flipKey = flipKey
      ..scope = _scope(context);
  }
}

class RenderFlipBox extends RenderProxyBox {
  RenderFlipBox(this._flipKey, this.scope);

  Object _flipKey;
  Object get flipKey => _flipKey;
  set flipKey(Object k) {
    if (k == _flipKey) return;
    scope?._detached(this);
    _stop();
    _flipKey = k;
  }

  FlipScopeState? scope;

  // The slide: from [_from] dp off its place at [_startAt], to 0.
  double _from = 0;
  Duration _startAt = Duration.zero;
  Duration _duration = Duration.zero;

  /// The slide is clipped to the row's place (into an empty list, the row
  /// comes out from under the card's header).
  bool _clip = false;

  /// How far it is drawn from its place, as of the last paint.
  double _dy = 0;

  bool _slidingAt(Duration now) =>
      _duration > Duration.zero && now - _startAt < _duration;

  double _offsetAt(Duration now) {
    if (!_slidingAt(now)) return 0;
    final t = (now - _startAt).inMicroseconds / _duration.inMicroseconds;
    return _from * (1 - Motion.ease.transform(t.clamp(0.0, 1.0)));
  }

  void _stop() {
    _duration = Duration.zero;
    _dy = 0;
  }

  /// Its top in the scroll view's content (or on screen, outside one).
  double _contentTop() {
    final viewport = RenderAbstractViewport.maybeOf(this);
    if (viewport is RenderViewportBase) {
      return getTransformTo(viewport).getTranslation().y +
          viewport.offset.pixels;
    }
    return localToGlobal(Offset.zero).dy;
  }

  @override
  void detach() {
    scope?._detached(this);
    _stop();
    super.detach();
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    scope?._place(this);
    final c = child;
    if (c == null) return;
    final at = offset.translate(0, _dy);
    if (_clip && _dy != 0) {
      context.pushClipRect(
        needsCompositing,
        offset,
        Offset.zero & size,
        (context, o) => context.paintChild(c, o.translate(0, _dy)),
      );
    } else {
      context.paintChild(c, at);
    }
  }

  @override
  void applyPaintTransform(RenderBox child, Matrix4 transform) {
    transform.translateByDouble(0.0, _dy, 0.0, 1.0);
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      result.addWithPaintOffset(
        offset: Offset(0, _dy),
        position: position,
        hitTest: (result, p) => super.hitTestChildren(result, position: p),
      );
}
