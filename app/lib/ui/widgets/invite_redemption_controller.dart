import 'package:flutter/foundation.dart';

import '../../auth/auth_controller.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../services/axon_bridge.dart';

enum InviteRedemptionPhase { idle, inspecting, ready, joining }

/// Owns the inspect-then-join flow for an invite code, shared by the paste dialog and the invite
/// screen. It keeps the code in memory only and never exposes it through [toString].
class InviteRedemptionController extends ChangeNotifier {
  InviteRedemptionController({required this.bridge, required this.controller});

  final AxonBridge bridge;
  final AuthController controller;

  InviteRedemptionPhase _phase = InviteRedemptionPhase.idle;
  BridgeInvitePreview? _preview;
  ApiError? _problem;
  String? _code;
  String? _inspectingCode;
  String? _readyCode;
  int _run = 0;
  bool _disposed = false;

  InviteRedemptionPhase get phase => _phase;
  BridgeInvitePreview? get preview => _preview;
  ApiError? get problem => _problem;

  void _update() {
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _code = null;
    super.dispose();
  }

  /// Inspects [rawCode] unless that same code is already being inspected or is ready.
  Future<void> inspect(String rawCode) async {
    final code = rawCode.trim();
    if (code.isEmpty) return;
    if (_inspectingCode == code || _readyCode == code) return;
    final run = ++_run;
    _inspectingCode = code;
    _code = code;
    _readyCode = null;
    _phase = InviteRedemptionPhase.inspecting;
    _preview = null;
    _problem = null;
    _update();
    final generation = controller.sessionGeneration;
    try {
      final data = await bridge.inspectInvite(code);
      if (_disposed || run != _run) return;
      if (!controller.isCurrentSession(generation)) return;
      _inspectingCode = null;
      _readyCode = code;
      _preview = data;
      _phase = InviteRedemptionPhase.ready;
      _update();
    } catch (error) {
      if (_disposed || run != _run) return;
      if (!controller.isCurrentSession(generation)) return;
      _inspectingCode = null;
      _readyCode = null;
      _code = null;
      final api = controller.handleError(error);
      if (_disposed || run != _run) return;
      if (api == null) {
        _phase = InviteRedemptionPhase.idle;
        _preview = null;
        _problem = null;
        _update();
        return;
      }
      _problem = api;
      _phase = InviteRedemptionPhase.idle;
      _update();
    }
  }

  Future<BridgeTeamMembership?> join() async {
    final code = _code;
    if (code == null) return null;
    final run = _run;
    _phase = InviteRedemptionPhase.joining;
    _problem = null;
    _update();
    final generation = controller.sessionGeneration;
    try {
      final joined = await bridge.redeemInvite(code);
      if (_disposed || run != _run) return null;
      if (!controller.isCurrentSession(generation)) return null;
      _phase = InviteRedemptionPhase.ready;
      _update();
      return joined;
    } catch (error) {
      if (_disposed || run != _run) return null;
      if (!controller.isCurrentSession(generation)) return null;
      final api = controller.handleError(error);
      if (_disposed || run != _run) return null;
      _problem = api;
      _phase = InviteRedemptionPhase.ready;
      _update();
      return null;
    }
  }

  void reset() {
    _run++;
    _code = null;
    _inspectingCode = null;
    _readyCode = null;
    _phase = InviteRedemptionPhase.idle;
    _preview = null;
    _problem = null;
    _update();
  }

  @override
  String toString() => 'InviteRedemptionController(${_phase.name})';
}
