import 'package:animations/animations.dart';
import 'package:dynamic_color/dynamic_color.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import 'providers/local_type_provider.dart';
import 'screens/connection_screen.dart';
import 'screens/input_screen.dart';
import 'screens/insights_screen.dart';
import 'screens/settings_screen.dart';
import 'theme/app_theme.dart';
import 'utils/update_dialog.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(
    MultiProvider(
      providers: [
        ChangeNotifierProvider(create: (_) => LocalTypeProvider()),
      ],
      child: const LocalTypeApp(),
    ),
  );
}

class LocalTypeApp extends StatelessWidget {
  const LocalTypeApp({super.key});

  @override
  Widget build(BuildContext context) {
    return Consumer<LocalTypeProvider>(
      builder: (context, provider, child) {
        return DynamicColorBuilder(
          builder: (lightDynamic, darkDynamic) {
            ColorScheme lightColorScheme;
            ColorScheme darkColorScheme;

            if (lightDynamic != null &&
                darkDynamic != null &&
                provider.useDynamicColor) {
              lightColorScheme = ColorScheme.fromSeed(
                seedColor: lightDynamic.primary,
                brightness: Brightness.light,
              ).harmonized();
              darkColorScheme = ColorScheme.fromSeed(
                seedColor: darkDynamic.primary,
                brightness: Brightness.dark,
              ).harmonized();
            } else {
              lightColorScheme = ColorScheme.fromSeed(
                seedColor: provider.seedColor,
                brightness: Brightness.light,
              );
              darkColorScheme = ColorScheme.fromSeed(
                seedColor: provider.seedColor,
                brightness: Brightness.dark,
              );
            }

            return MaterialApp(
              title: 'LocalType',
              debugShowCheckedModeBanner: false,
              theme: AppTheme.lightTheme(
                seedColor: provider.seedColor,
                colorScheme: lightColorScheme,
                useSystemFont: provider.useSystemFont,
              ),
              darkTheme: AppTheme.darkTheme(
                seedColor: provider.seedColor,
                colorScheme: darkColorScheme,
                useSystemFont: provider.useSystemFont,
              ),
              themeMode: provider.isDarkMode ? ThemeMode.dark : ThemeMode.light,
              home: const MainScreen(),
            );
          },
        );
      },
    );
  }
}

class MainScreen extends StatefulWidget {
  const MainScreen({super.key});

  @override
  State<MainScreen> createState() => _MainScreenState();
}

class _MainScreenState extends State<MainScreen> {
  int _selectedIndex = 0;
  int _lastIndex = 0;
  bool _updateDialogShown = false;
  bool _pairingDialogOpen = false;
  LocalTypeProvider? _provider;

  static const List<Widget> _screens = <Widget>[
    ConnectionScreen(),
    InputScreen(),
    InsightsScreen(),
    SettingsScreen(),
  ];

  @override
  void initState() {
    super.initState();
    _provider = context.read<LocalTypeProvider>();
    _provider!.addListener(_onProviderUpdate);
    _provider!.onPairingRequired = (_) {
      if (!mounted || _pairingDialogOpen) return;
      _showPairingDialog();
    };
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _onProviderUpdate();
    });
  }

  @override
  void dispose() {
    _provider?.removeListener(_onProviderUpdate);
    _provider?.onPairingRequired = null;
    super.dispose();
  }

  void _onProviderUpdate() {
    if (!mounted || _updateDialogShown) return;
    final provider = _provider;
    if (provider == null) return;
    if (!provider.isCheckingUpdate &&
        provider.updateInfo?.available == true &&
        provider.updateInfo?.skipped != true) {
      _updateDialogShown = true;
      showUpdateDialog(context, provider, provider.updateInfo!);
    }
  }

  Future<void> _showPairingDialog() async {
    final provider = _provider;
    if (provider == null) return;
    _pairingDialogOpen = true;
    await showDialog<void>(
      context: context,
      barrierDismissible: false,
      builder: (_) => _PairingCodeDialog(provider: provider),
    );
    _pairingDialogOpen = false;
  }

  void _onItemTapped(int index) {
    if (index == _selectedIndex) return;
    setState(() {
      _lastIndex = _selectedIndex;
      _selectedIndex = index;
    });
  }

  @override
  Widget build(BuildContext context) {
    final provider = Provider.of<LocalTypeProvider>(context);
    final isReverse = _selectedIndex < _lastIndex;

    return Scaffold(
      body: PageTransitionSwitcher(
        duration: const Duration(milliseconds: 400),
        reverse: isReverse,
        transitionBuilder: (child, primaryAnimation, secondaryAnimation) {
          switch (provider.pageTransitionType) {
            case 'sharedAxisX':
              return SharedAxisTransition(
                animation: primaryAnimation,
                secondaryAnimation: secondaryAnimation,
                transitionType: SharedAxisTransitionType.horizontal,
                child: child,
              );
            case 'sharedAxisY':
              return SharedAxisTransition(
                animation: primaryAnimation,
                secondaryAnimation: secondaryAnimation,
                transitionType: SharedAxisTransitionType.vertical,
                child: child,
              );
            case 'sharedAxisZ':
              return SharedAxisTransition(
                animation: primaryAnimation,
                secondaryAnimation: secondaryAnimation,
                transitionType: SharedAxisTransitionType.scaled,
                child: child,
              );
            case 'fadeThrough':
              return FadeThroughTransition(
                animation: primaryAnimation,
                secondaryAnimation: secondaryAnimation,
                child: child,
              );
            default:
              return child;
          }
        },
        child: KeyedSubtree(
          key: ValueKey<int>(_selectedIndex),
          child: _screens[_selectedIndex],
        ),
      ),
      bottomNavigationBar: NavigationBar(
        onDestinationSelected: _onItemTapped,
        selectedIndex: _selectedIndex,
        destinations: const <Widget>[
          NavigationDestination(
            icon: Icon(Icons.sensors_outlined),
            selectedIcon: Icon(Icons.sensors_rounded),
            label: '连接',
          ),
          NavigationDestination(
            icon: Icon(Icons.keyboard_alt_outlined),
            selectedIcon: Icon(Icons.keyboard_alt),
            label: '键盘',
          ),
          NavigationDestination(
            icon: Icon(Icons.insights_outlined),
            selectedIcon: Icon(Icons.insights_rounded),
            label: '成就',
          ),
          NavigationDestination(
            icon: Icon(Icons.settings_outlined),
            selectedIcon: Icon(Icons.settings),
            label: '设置',
          ),
        ],
      ),
    );
  }
}

class _PairingCodeDialog extends StatefulWidget {
  final LocalTypeProvider provider;

  const _PairingCodeDialog({required this.provider});

  @override
  State<_PairingCodeDialog> createState() => _PairingCodeDialogState();
}

class _PairingCodeDialogState extends State<_PairingCodeDialog> {
  final TextEditingController _codeController = TextEditingController();
  String? _errorText;
  bool _submitting = false;
  bool _closed = false;

  @override
  void initState() {
    super.initState();
    widget.provider.addListener(_onProviderChanged);
    widget.provider.onPairingError = (msg) {
      if (_closed || !mounted) return;
      setState(() {
        _submitting = false;
        _errorText = msg;
        _codeController.clear();
      });
    };
  }

  @override
  void dispose() {
    widget.provider.removeListener(_onProviderChanged);
    widget.provider.onPairingError = null;
    _codeController.dispose();
    super.dispose();
  }

  void _closeDialog() {
    if (_closed || !mounted) return;
    _closed = true;
    widget.provider.removeListener(_onProviderChanged);
    widget.provider.onPairingError = null;
    if (ModalRoute.of(context)?.isCurrent ?? false) {
      Navigator.of(context).pop();
    }
  }

  void _onProviderChanged() {
    if (_closed || !mounted) return;
    final done = widget.provider.authStatus == AuthStatus.authenticated ||
        widget.provider.status != ConnectionStatus.connected;
    if (done) {
      _closeDialog();
    }
  }

  void _submit() {
    final code = _codeController.text.trim();
    if (code.length != 6 || _submitting) return;
    setState(() {
      _submitting = true;
      _errorText = null;
    });
    widget.provider.submitPairingCode(code);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return AlertDialog(
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24)),
      icon: Icon(Icons.lock_outline,
          size: 40, color: theme.colorScheme.primary),
      title: const Text('设备配对'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            '请输入电脑端弹窗中显示的 6 位验证码',
            style: theme.textTheme.bodyMedium?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
            textAlign: TextAlign.center,
          ),
          const SizedBox(height: 24),
          TextField(
            controller: _codeController,
            keyboardType: TextInputType.number,
            textAlign: TextAlign.center,
            maxLength: 6,
            autofocus: true,
            onChanged: (_) {
              if (_errorText != null) setState(() => _errorText = null);
            },
            style: const TextStyle(
                fontSize: 28,
                letterSpacing: 12,
                fontWeight: FontWeight.bold),
            decoration: InputDecoration(
              counterText: '',
              filled: true,
              fillColor: theme.colorScheme.surfaceContainerHighest,
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(16),
                borderSide: BorderSide.none,
              ),
              contentPadding:
                  const EdgeInsets.symmetric(vertical: 20, horizontal: 16),
            ),
            inputFormatters: [FilteringTextInputFormatter.digitsOnly],
          ),
          if (_errorText != null) ...[
            const SizedBox(height: 12),
            Text(
              _errorText!,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.error,
              ),
              textAlign: TextAlign.center,
            ),
          ],
        ],
      ),
      actions: [
        TextButton(
          onPressed: () {
            _closeDialog();
            widget.provider.disconnect();
          },
          child: const Text('取消'),
        ),
        FilledButton(
          onPressed: _submitting ? null : _submit,
          child: const Text('确认'),
        ),
      ],
    );
  }
}
