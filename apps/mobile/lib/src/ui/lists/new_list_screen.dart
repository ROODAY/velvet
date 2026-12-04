import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../scope.dart';

/// Full-screen "Create new list". Pops with the new list's key.
class NewListScreen extends StatefulWidget {
  const NewListScreen({super.key});

  @override
  State<NewListScreen> createState() => _NewListScreenState();
}

class _NewListScreenState extends State<NewListScreen> {
  final _name = TextEditingController();
  String? _error;
  bool _busy = false;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  bool get _canSave => _name.text.trim().isNotEmpty && !_busy;

  Future<void> _done() async {
    if (!_canSave) return;
    final scope = PrioScope.of(context);
    final router = GoRouter.of(context);
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final out = await scope.engine.exec(
        CommandDto.createList(name: _name.text.trim()),
      );
      scope.sync.onLocalEdit();
      scope.views.refresh();
      if (!mounted) return;
      router.pop(out is CommandOutputDto_List ? out.field0 : null);
    } on PrioException catch (e) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _error = e.kind == 'duplicate_list_name'
            ? 'A list with this name already exists'
            : 'Couldn\'t create the list';
      });
    } on Object {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _error = 'Couldn\'t create the list';
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: IconButton(
          tooltip: 'Close',
          icon: const Icon(Icons.close),
          onPressed: () => context.pop(),
        ),
        title: const Text('Create new list'),
        actions: [
          TextButton(
            onPressed: _canSave ? _done : null,
            child: const Text('Done'),
          ),
          const SizedBox(width: 8),
        ],
      ),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: TextField(
          controller: _name,
          autofocus: true,
          textInputAction: TextInputAction.done,
          textCapitalization: TextCapitalization.sentences,
          onChanged: (_) => setState(() => _error = null),
          onSubmitted: (_) => _done(),
          decoration: InputDecoration(
            hintText: 'Enter list title',
            errorText: _error,
            border: const OutlineInputBorder(),
          ),
        ),
      ),
    );
  }
}
