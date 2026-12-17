import { useState, useEffect, useCallback, useRef, createContext, useContext, ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { HashRouter, Routes, Route, Link, useLocation } from "react-router-dom";
import {
  Settings, Moon, Monitor,
  Wifi, Activity, Smartphone, Power, Trash2, Edit2, ScrollText, CheckCircle2,
  Download, RefreshCw, Check, AlertCircle
} from "lucide-react";

interface ServerInfo {
  ip: string;
  port: number;
  device_name: string;
  server_id: string;
  discovery_interface: string | null;
  running: boolean;
  error: string | null;
}

interface DeviceItem {
  id: string;
  name: string;
  alias: string | null;
  os: string | null;
  current_ip: string | null;
}

interface PairingRequest {
  code: string;
  device_name: string;
  device_id: string;
}

interface AppConfig {
  device_name: string;
  server_id: string;
  discovery_interface: string | null;
  port: number;
  skipped_version: string | null;
}

interface NetworkInterface {
  name: string;
  ip: string;
}

type ThemeMode = 'system' | 'light' | 'dark';
interface ThemeContextType {
  theme: ThemeMode;
  setTheme: (t: ThemeMode) => void;
}
const ThemeContext = createContext<ThemeContextType>({
  theme: 'system', setTheme: () => { },
});

function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<ThemeMode>(() => (localStorage.getItem('theme') as ThemeMode) || 'system');

  useEffect(() => {
    localStorage.setItem('theme', theme);
    const root = window.document.documentElement;
    root.classList.remove('light', 'dark');

    const computeTheme = () => {
      if (theme === 'system') {
        return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
      }
      return theme;
    };

    root.classList.add(computeTheme());

    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = () => {
      if (theme === 'system') {
        root.classList.remove('light', 'dark');
        root.classList.add(mq.matches ? 'dark' : 'light');
      }
    };
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [theme]);

  return <ThemeContext.Provider value={{ theme, setTheme }}>{children}</ThemeContext.Provider>;
}

interface SidebarItemProps {
  icon: typeof Monitor;
  active: boolean;
  onClick?: () => void;
  to?: string;
}

function SidebarItem({ icon: Icon, active, onClick, to }: SidebarItemProps) {
  const content = (
    <div className={`p-3 rounded-2xl transition-all duration-300 cursor-pointer mb-4 group relative flex items-center justify-center
      ${active ? 'bg-accent-blue text-white shadow-lg shadow-accent-blue/30' : 'text-text-secondary hover:bg-white/10 hover:text-text-primary'}`}
    >
      <Icon size={22} strokeWidth={active ? 2.5 : 2} />
      {active && <div className="absolute inset-0 bg-white/20 rounded-2xl animate-pulse" />}
    </div>
  );

  return to ? <Link to={to}>{content}</Link> : <div onClick={onClick}>{content}</div>;
}

function Dashboard({
  serverInfo,
  connectedCount,
  onRefresh,
}: {
  serverInfo: ServerInfo | null;
  connectedCount: number;
  onRefresh: () => void;
}) {
  const isError = serverInfo !== null && !serverInfo.running && Boolean(serverInfo.error);
  const isCustomPort = serverInfo !== null && serverInfo.port !== 8765;

  return (
    <div className="flex flex-col h-full w-full max-w-4xl mx-auto relative z-10 px-8 py-6">
      <div className="flex items-center justify-between mb-10">
        <div>
          <h1 className="text-4xl font-black font-heading tracking-tighter text-text-primary">运行状态</h1>
          <p className="text-text-secondary text-base">LocalType 服务正在后台运行</p>
        </div>
        <div className="flex items-center gap-3 px-5 py-2 rounded-2xl bg-bg-card border border-border-subtle shadow-sm">
          <div
            className={`w-2.5 h-2.5 rounded-full ${
              isError
                ? 'bg-accent-destruct'
                : connectedCount > 0
                  ? 'bg-accent-green animate-pulse shadow-[0_0_12px_rgba(34,197,94,0.6)]'
                  : 'bg-text-muted'
            }`}
          />
          <span className="text-sm font-bold tracking-tight text-text-primary">
            {isError ? "服务异常" : connectedCount > 0 ? "已连接通信中" : "空闲中"}
          </span>
        </div>
      </div>

      {isError && (
        <div className="mb-6 p-4 rounded-3xl bg-accent-destruct/10 border border-accent-destruct/30 flex items-center justify-between gap-4">
          <div className="flex items-center gap-3 min-w-0">
            <AlertCircle size={20} className="text-accent-destruct shrink-0" />
            <p className="text-sm font-bold text-accent-destruct truncate">{serverInfo?.error}</p>
          </div>
          <Link
            to="/settings"
            className="px-4 py-2 rounded-xl bg-accent-destruct text-white text-xs font-bold shrink-0 hover:opacity-90 transition"
          >
            更换端口
          </Link>
        </div>
      )}

      <div className="grid grid-cols-2 lg:grid-cols-4 gap-6 mb-10">
        <div className="glass-card p-6 rounded-4xl border-white/5 flex flex-col justify-between min-h-40">
          <div className="space-y-3">
            <div className="flex items-center justify-between">
              <div className="p-3 bg-accent-blue/10 rounded-2xl w-fit text-accent-blue"><Wifi size={24} /></div>
              <button
                onClick={onRefresh}
                title="刷新地址"
                className="p-2 rounded-xl text-text-muted hover:text-accent-blue hover:bg-white/10 transition cursor-pointer"
              >
                <RefreshCw size={14} />
              </button>
            </div>
            <p className="text-sm font-bold text-text-secondary opacity-60 uppercase tracking-widest">内网地址</p>
          </div>
          <p className="text-lg font-mono font-black text-text-primary break-all leading-tight">
            {serverInfo?.ip || "获取中..."}
            {serverInfo?.ip && <span className="text-text-secondary/40 mx-1.5">·</span>}
            {serverInfo?.ip && <span className="text-accent-blue">#{serverInfo.ip.split('.').pop()}</span>}
          </p>
        </div>

        <div className="glass-card p-6 rounded-4xl border-white/5 flex flex-col justify-between min-h-40">
          <div className="space-y-3">
            <div className="p-3 bg-accent-green/10 rounded-2xl w-fit text-accent-green"><Activity size={24} /></div>
            <p className="text-sm font-bold text-text-secondary opacity-60 uppercase tracking-widest">通信端口</p>
          </div>
          <div className="flex items-baseline gap-2">
            <p className={`text-2xl font-mono font-black ${isError ? 'text-accent-destruct' : isCustomPort ? 'text-accent-blue' : 'text-text-primary'}`}>
              {serverInfo?.port || "..."}
            </p>
            {isCustomPort && !isError && (
              <span className="text-[10px] font-bold px-2 py-0.5 rounded-full bg-accent-blue/10 text-accent-blue">自定义</span>
            )}
          </div>
        </div>

        <div className="glass-card p-6 rounded-4xl border-white/5 flex flex-col justify-between min-h-40">
          <div className="space-y-3">
            <div className="p-3 bg-accent-purple/10 rounded-2xl w-fit text-accent-purple"><Monitor size={24} /></div>
            <p className="text-sm font-bold text-text-secondary opacity-60 uppercase tracking-widest">本机名称</p>
          </div>
          <p className="text-xl font-black text-text-primary truncate">{serverInfo?.device_name || "..."}</p>
        </div>

        <div className="glass-card p-6 rounded-4xl border-white/5 flex flex-col justify-between min-h-40">
          <div className="space-y-3">
            <div className="p-3 bg-white/5 rounded-2xl w-fit text-text-primary"><Smartphone size={24} /></div>
            <p className="text-sm font-bold text-text-secondary opacity-60 uppercase tracking-widest">活跃连接</p>
          </div>
          <div className="flex items-baseline gap-2">
            <span className="text-4xl font-black text-accent-blue">{connectedCount}</span>
            <span className="text-text-muted font-bold italic">Active</span>
          </div>
        </div>
      </div>

      <div className="h-8" />
    </div>
  );
}

function DevicesPage({
  devices,
  onRemoveDevice,
  onUpdateAlias,
}: {
  devices: DeviceItem[];
  onRemoveDevice: (id: string) => Promise<void>;
  onUpdateAlias: (id: string, alias: string) => Promise<void>;
}) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [aliasBuffer, setAliasBuffer] = useState("");
  const savingRef = useRef(false);

  const handleStartEdit = (device: DeviceItem) => {
    setEditingId(device.id);
    setAliasBuffer(device.alias || "");
  };

  const handleSaveEdit = async (id: string) => {
    if (savingRef.current) return;
    savingRef.current = true;
    try {
      await onUpdateAlias(id, aliasBuffer);
      setEditingId(null);
    } finally {
      savingRef.current = false;
    }
  };

  return (
    <div className="flex flex-col h-full w-full max-w-3xl mx-auto px-6 py-4 space-y-8 pb-12">
      <div>
        <h1 className="text-3xl font-bold font-heading tracking-tight text-text-primary">设备管理</h1>
        <p className="text-text-secondary text-sm">查看、重命名或取消已配对设备的授权</p>
      </div>

      {devices.length === 0 ? (
        <div className="glass-card rounded-4xl h-64 flex flex-col items-center justify-center text-text-muted gap-4">
          <Smartphone size={48} className="opacity-20" />
          <p>暂无已配对设备</p>
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {devices.map((device) => (
            <div key={device.id} className="glass-card p-6 rounded-3xl border-white/5 space-y-5 group relative overflow-hidden transition-all hover:border-white/10">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-3">
                  <div className={`p-2.5 rounded-xl relative ${device.current_ip ? 'bg-accent-green/10 text-accent-green' : 'bg-white/5 text-text-muted'}`}>
                    <Smartphone size={20} />
                    <div className={`absolute -top-1 -right-1 w-3 h-3 rounded-full border-2 border-bg-deep ${device.current_ip ? 'bg-accent-green' : 'bg-text-muted/40'}`} />
                  </div>
                  <div>
                    {editingId === device.id ? (
                      <input
                        autoFocus
                        value={aliasBuffer}
                        onChange={(e) => setAliasBuffer(e.target.value)}
                        onBlur={() => handleSaveEdit(device.id)}
                        onKeyDown={(e) => e.key === 'Enter' && handleSaveEdit(device.id)}
                        className="bg-bg-deep/50 border border-accent-blue rounded-lg px-2 py-0.5 text-sm focus:outline-none"
                      />
                    ) : (
                      <h3 className="font-bold text-text-primary flex items-center gap-2">
                        {device.alias || device.name}
                        <button onClick={() => handleStartEdit(device)} className="opacity-0 group-hover:opacity-100 transition p-1 hover:bg-white/10 rounded-md cursor-pointer ml-1">
                          <Edit2 size={12} className="text-accent-blue" />
                        </button>
                      </h3>
                    )}
                    <p className="text-[10px] text-text-secondary opacity-60 font-medium tracking-tight truncate max-w-[120px]">{device.name}</p>
                  </div>
                </div>
                <button
                  onClick={() => onRemoveDevice(device.id)}
                  className="p-2 text-text-muted hover:text-accent-destruct hover:bg-accent-destruct/10 rounded-xl transition cursor-pointer"
                >
                  <Trash2 size={18} />
                </button>
              </div>

              <div className="grid grid-cols-2 gap-4 pt-2">
                <div className="space-y-1">
                  <p className="text-[10px] uppercase tracking-widest text-text-muted font-bold opacity-50 underline decoration-white/5 underline-offset-4">当前连接地址</p>
                  <p className={`text-sm font-mono font-bold ${device.current_ip ? 'text-accent-blue' : 'text-text-muted italic'}`}>
                    {device.current_ip || "未连接"}
                  </p>
                </div>
                <div className="space-y-1">
                  <p className="text-[10px] uppercase tracking-widest text-text-muted font-bold opacity-50 underline decoration-white/5 underline-offset-4">设备平台</p>
                  <p className={`text-sm font-mono font-bold ${device.current_ip ? 'text-accent-blue' : 'text-text-muted'}`}>
                    {device.os ? device.os.toUpperCase() : "UNKNOWN"}
                  </p>
                </div>
              </div>
            </div>
          ))}
        </div>
      )}

      <div className="bg-accent-blue/5 p-4 rounded-2xl border border-accent-blue/10">
        <p className="text-xs text-accent-blue/80 leading-relaxed font-medium">
          <b>安全提示:</b> 移除设备后，该设备持有的令牌将失效，下次连接需重新验证。
        </p>
      </div>
    </div>
  );
}

function SettingsPage({ onRefresh, currentVersion, updateStatus, onCheckUpdate }: {
  onRefresh: () => void;
  currentVersion: string;
  updateStatus: string;
  onCheckUpdate: () => void;
}) {
  const [autoStart, setAutoStart] = useState(false);
  const [deviceName, setDeviceName] = useState("");
  const [nameError, setNameError] = useState("");
  const [portInput, setPortInput] = useState("8765");
  const [portSaved, setPortSaved] = useState(false);
  const [portError, setPortError] = useState("");
  const [networkInterfaces, setNetworkInterfaces] = useState<NetworkInterface[]>([]);
  const [discoveryInterface, setDiscoveryInterface] = useState("");
  const [saved, setSaved] = useState(false);
  const [interfaceSaved, setInterfaceSaved] = useState(false);
  const { theme, setTheme } = useContext(ThemeContext);

  useEffect(() => {
    invoke<AppConfig>("get_app_config").then(cfg => {
      setDeviceName(cfg.device_name || "");
      setDiscoveryInterface(cfg.discovery_interface || "");
      setPortInput(String(cfg.port || 8765));
    });

    invoke<{ interfaces: NetworkInterface[]; selected: string | null }>("get_network_interfaces").then(data => {
      setNetworkInterfaces(data.interfaces || []);
      if (typeof data.selected === 'string') {
        setDiscoveryInterface(data.selected);
      }
    });

    import("@tauri-apps/plugin-autostart").then(async (autostart) => {
      try { setAutoStart(await autostart.isEnabled()); } catch { }
    });
  }, []);

  const handleNameSave = async () => {
    setNameError("");
    try {
      const updated = await invoke<string>("update_device_name", { name: deviceName });
      setDeviceName(updated);
      setSaved(true);
      onRefresh();
      setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      setNameError(String(e));
    }
  };

  const handlePortSave = async () => {
    setPortError("");
    const parsed = Number(portInput.trim());
    if (!Number.isInteger(parsed) || parsed < 1024 || parsed > 65535) {
      setPortError("请输入 1024 到 65535 之间的整数");
      return;
    }
    try {
      await invoke<number>("update_server_port", { port: parsed });
      setPortSaved(true);
      onRefresh();
      setTimeout(() => setPortSaved(false), 2000);
    } catch (e) {
      setPortError(String(e));
    }
  };

  const toggleAutoStart = async () => {
    const autostart = await import("@tauri-apps/plugin-autostart");
    if (autoStart) {
      await autostart.disable();
    } else {
      await autostart.enable();
    }
    setAutoStart(await autostart.isEnabled());
  };

  const handleInterfaceSave = async () => {
    try {
      await invoke("update_discovery_interface", {
        interfaceName: discoveryInterface || null,
      });
      setInterfaceSaved(true);
      onRefresh();
      setTimeout(() => setInterfaceSaved(false), 2000);
    } catch (e) {
      console.error(e);
    }
  };

  return (
    <div className="flex flex-col min-h-full p-6 space-y-8 animate-fade-in max-w-2xl mx-auto">
      <h1 className="text-3xl font-bold font-heading tracking-tight">设置</h1>

      <div className="glass-card rounded-3xl overflow-hidden divide-y divide-border-subtle">
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"> <Monitor size={20} /> </div>
            <div>
              <p className="text-sm font-bold">设备显示名称</p>
              <p className="text-xs text-text-secondary">手机端搜索时显示的名称</p>
            </div>
          </div>
          <div className="flex gap-2">
            <input
              value={deviceName}
              onChange={(e) => { setDeviceName(e.target.value); setNameError(""); }}
              className="flex-1 bg-bg-deep/50 border border-border-subtle rounded-xl px-4 py-2 text-sm focus:outline-none focus:border-accent-blue transition"
              placeholder="输入设备名称"
            />
            <button
              onClick={handleNameSave}
              className={`px-6 py-2 rounded-xl text-sm font-bold transition-all cursor-pointer ${saved ? 'bg-accent-green text-white' : 'bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30'}`}
            >
              {saved ? '已保存' : '更新'}
            </button>
          </div>
          {nameError && <p className="text-xs text-accent-destruct">{nameError}</p>}
        </div>

        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-green/10 rounded-xl text-accent-green"> <Activity size={20} /> </div>
            <div>
              <p className="text-sm font-bold">通信端口</p>
              <p className="text-xs text-text-secondary">默认 8765，端口冲突时可更换</p>
            </div>
          </div>
          <div className="flex gap-2">
            <input
              type="number"
              min={1024}
              max={65535}
              value={portInput}
              onChange={(e) => { setPortInput(e.target.value); setPortError(""); }}
              className="flex-1 bg-bg-deep/50 border border-border-subtle rounded-xl px-4 py-2 text-sm font-mono focus:outline-none focus:border-accent-blue transition"
              placeholder="8765"
            />
            <button
              onClick={handlePortSave}
              className={`px-6 py-2 rounded-xl text-sm font-bold transition-all cursor-pointer ${portSaved ? 'bg-accent-green text-white' : 'bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30'}`}
            >
              {portSaved ? '已生效' : '应用'}
            </button>
          </div>
          {portError && <p className="text-xs text-accent-destruct">{portError}</p>}
        </div>

        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"> <Wifi size={20} /> </div>
            <div>
              <p className="text-sm font-bold">发现响应网卡</p>
              <p className="text-xs text-text-secondary">选择与移动端相同网段的网卡</p>
            </div>
          </div>
          <div className="flex gap-2">
            <select
              value={discoveryInterface}
              onChange={(e) => setDiscoveryInterface(e.target.value)}
              className="flex-1 bg-bg-deep/50 border border-border-subtle rounded-xl px-4 py-2 text-sm focus:outline-none focus:border-accent-blue transition cursor-pointer appearance-none bg-[url('data:image/svg+xml;charset=utf-8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20fill%3D%22none%22%20viewBox%3D%220%200%2024%2024%22%20stroke%3D%22currentColor%22%3E%3Cpath%20stroke-linecap%3D%22round%22%20stroke-linejoin%3D%22round%22%20stroke-width%3D%222%22%20d%3D%22m19%209-7%207-7-7%22%20%2F%3E%3C%2Fsvg%3E')] bg-size-[1.25rem_1.25rem] bg-position-[right_1rem_center] bg-no-repeat pr-10"
            >
              <option value="">自动选择（默认）</option>
              {networkInterfaces.map((item) => (
                <option key={`${item.name}-${item.ip}`} value={item.name}>
                  {item.name} ({item.ip})
                </option>
              ))}
            </select>
            <button
              onClick={handleInterfaceSave}
              className={`px-6 py-2 rounded-xl text-sm font-bold transition-all cursor-pointer ${interfaceSaved ? 'bg-accent-green text-white' : 'bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30'}`}
            >
              {interfaceSaved ? '已保存' : '应用'}
            </button>
          </div>
          {networkInterfaces.length === 0 && (
            <p className="text-xs text-text-secondary mt-2">未检测到可用网卡，将继续使用自动地址。</p>
          )}
        </div>

        <div className="p-6 flex items-center justify-between hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"> <Moon size={20} /> </div>
            <div>
              <p className="text-sm font-bold">外观主题</p>
              <p className="text-xs text-text-secondary">当前模式: {theme === 'system' ? '跟随系统' : theme === 'dark' ? '深色' : '浅色'}</p>
            </div>
          </div>
          <div className="flex p-1 bg-bg-deep/50 rounded-xl border border-border-subtle">
            {(['system', 'light', 'dark'] as const).map((t) => (
              <button
                key={t}
                onClick={() => setTheme(t)}
                className={`px-3 py-1.5 rounded-lg text-xs font-bold transition-all cursor-pointer ${theme === t ? 'bg-white text-accent-blue shadow-sm shadow-black/5' : 'text-text-muted hover:text-text-primary'}`}
              >
                {t.toUpperCase()}
              </button>
            ))}
          </div>
        </div>

        <div className="p-6 flex items-center justify-between hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-green/10 rounded-xl text-accent-green"> <Power size={20} /> </div>
            <div>
              <p className="text-sm font-bold">开机自启</p>
              <p className="text-xs text-text-secondary">在系统登录时自动启动</p>
            </div>
          </div>
          <div
            onClick={toggleAutoStart}
            className={`w-12 h-6 rounded-full relative transition-colors cursor-pointer ${autoStart ? 'bg-accent-green' : 'bg-text-muted/30'}`}
          >
            <div className={`absolute top-1 left-1 w-4 h-4 rounded-full bg-white shadow-sm transition-transform ${autoStart ? 'translate-x-6' : ''}`} />
          </div>
        </div>

        <div className="p-6 flex items-center justify-between hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"> <Download size={20} /> </div>
            <div>
              <p className="text-sm font-bold">检查更新</p>
              <p className="text-xs text-text-secondary">当前版本: v{currentVersion}</p>
            </div>
          </div>

          {updateStatus === "checking" ? (
            <div className="flex items-center gap-2 text-text-secondary">
              <RefreshCw size={16} className="animate-spin" />
              <span className="text-sm">检查中...</span>
            </div>
          ) : updateStatus === "up-to-date" ? (
            <div className="flex items-center gap-2 text-accent-green">
              <Check size={16} />
              <span className="text-sm font-bold">已是最新版本</span>
            </div>
          ) : updateStatus === "error" ? (
            <button
              onClick={onCheckUpdate}
              className="flex items-center gap-2 text-accent-destruct text-sm hover:underline cursor-pointer"
            >
              <AlertCircle size={16} />
              <span>重试</span>
            </button>
          ) : (
            <button
              onClick={onCheckUpdate}
              className="px-6 py-2 rounded-xl text-sm font-bold bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30 transition-all cursor-pointer"
            >
              检查更新
            </button>
          )}
        </div>
      </div>

      <div className="text-center mt-auto">
        <p className="text-[10px] text-text-muted font-mono tracking-widest uppercase">LocalType v{currentVersion}</p>
      </div>
    </div>
  );
}

function LogPage({ logs }: { logs: string[] }) {
  return (
    <div className="flex flex-col h-full w-full max-w-3xl mx-auto px-6 py-4 space-y-6 pb-12">
      <div>
        <h1 className="text-3xl font-bold font-heading tracking-tight text-text-primary">系统日志</h1>
        <p className="text-text-secondary text-sm">实时监控服务器状态与设备通信历史</p>
      </div>

      <div className="glass-card rounded-3xl p-4 bg-black/20 font-mono text-[11px] leading-relaxed h-[500px] overflow-y-auto scrollbar-none border border-white/5">
        {logs.length === 0 ? (
          <div className="h-full flex items-center justify-center text-text-muted opacity-30">
            等待系统事件...
          </div>
        ) : (
          <div className="space-y-1.5">
            {logs.map((log, i) => (
              <div key={i} className="flex gap-3 animate-fade-in group">
                <span className="text-text-muted opacity-40 shrink-0">[{i}]</span>
                <span className="text-text-secondary group-hover:text-text-primary transition-colors">{log}</span>
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="text-[10px] text-text-muted italic">
        * 日志仅在当前会话保存，重启后将清空。
      </div>
    </div>
  );
}

function AppLayout() {
  const [serverInfo, setServerInfo] = useState<ServerInfo | null>(null);
  const [connectedCount, setConnectedCount] = useState(0);
  const [devices, setDevices] = useState<DeviceItem[]>([]);
  const [pairing, setPairing] = useState<PairingRequest | null>(null);
  const [pairingSuccess, setPairingSuccess] = useState(false);
  const [logs, setLogs] = useState<string[]>([]);
  const location = useLocation();

  const [currentVersion, setCurrentVersion] = useState("");
  const [latestVersion, setLatestVersion] = useState("");
  const [updateStatus, setUpdateStatus] = useState<"idle" | "checking" | "available" | "up-to-date" | "error">("idle");
  const [releaseNotes, setReleaseNotes] = useState("");
  const [downloadUrl, setDownloadUrl] = useState("");
  const [updateSkipped, setUpdateSkipped] = useState(false);
  const [updateDialogDismissed, setUpdateDialogDismissed] = useState(false);
  const manualCheckRef = useRef(false);
  const isCheckingRef = useRef(false);

  const addLog = useCallback((msg: string) => {
    const time = new Date().toLocaleTimeString();
    setLogs(prev => [`[${time}] ${msg}`, ...prev].slice(0, 100));
  }, []);

  const fetchData = useCallback(async () => {
    try {
      setServerInfo(await invoke<ServerInfo>("get_server_info"));
      setDevices(await invoke<DeviceItem[]>("get_devices"));
    } catch { }
  }, []);

  const handleRemoveDevice = async (deviceId: string) => {
    await invoke("remove_device", { deviceId });
    fetchData();
  };

  const handleUpdateAlias = async (deviceId: string, alias: string) => {
    await invoke("update_device_alias", { deviceId, alias });
    fetchData();
  };

  const handleCancelPairing = async () => {
    if (pairing && !pairingSuccess) {
      try {
        await invoke("cancel_pairing", { deviceId: pairing.device_id });
      } catch { }
    }
    setPairing(null);
  };

  const handleCheckUpdate = useCallback(async (silent = false) => {
    if (isCheckingRef.current) return;
    isCheckingRef.current = true;
    setUpdateStatus("checking");
    try {
      const result = await invoke<{
        available: boolean;
        latest_version?: string;
        release_notes?: string;
        download_url?: string;
        skipped?: boolean;
      }>("check_for_updates");
      if (result.available) {
        setUpdateStatus("available");
        setLatestVersion(result.latest_version || "");
        setReleaseNotes(result.release_notes || "");
        setDownloadUrl(result.download_url || "");
        setUpdateSkipped(result.skipped || false);
      } else {
        setUpdateStatus("up-to-date");
      }
    } catch {
      if (!silent) setUpdateStatus("error");
      else setUpdateStatus("idle");
    } finally {
      isCheckingRef.current = false;
    }
  }, []);

  const handleOpenDownload = async () => {
    if (downloadUrl) {
      await invoke("open_download_page", { url: downloadUrl });
    }
  };

  const handleSkipVersion = async () => {
    await invoke("skip_version", { version: latestVersion });
    setUpdateStatus("idle");
    setUpdateDialogDismissed(true);
  };

  useEffect(() => {
    fetchData();
    invoke<string>("get_current_version").then(v => setCurrentVersion(v));
    handleCheckUpdate(true);

    const onWindowFocus = () => {
      fetchData();
    };
    window.addEventListener("focus", onWindowFocus);

    const listeners = [
      listen<{ text: string }>("status-changed", (e) => {
        addLog(e.payload.text);
      }),
      listen<{ count: number }>("connection-changed", (e) => {
        setConnectedCount(e.payload.count);
        fetchData();
        addLog(e.payload.count > 0 ? "新设备已建立 WebSocket 会话" : "会话已断开");
      }),
      listen("server-state-changed", () => {
        fetchData();
      }),
      listen<PairingRequest>("pairing-requested", (e) => {
        setPairingSuccess(false);
        setPairing(e.payload);
        addLog(`收到配对请求: ${e.payload.device_name}`);
      }),
      listen("pairing-success", () => {
        setPairingSuccess(true);
        addLog("验证码校验通过，配对已完成");
      }),
      listen("devices-changed", () => {
        fetchData();
        addLog("设备列表已同步更新");
      }),
    ];
    return () => {
      window.removeEventListener("focus", onWindowFocus);
      listeners.forEach(l => l.then(f => f()));
    };
  }, [fetchData, addLog, handleCheckUpdate]);

  return (
    <div className="flex w-screen h-screen bg-bg-deep text-text-primary select-none overflow-hidden">
      <aside data-tauri-drag-region className="w-24 bg-bg-glass backdrop-blur-2xl flex flex-col items-center py-8 z-20 border-r border-border-subtle">
        <div className="mb-10">
          <div className={`w-12 h-12 rounded-2xl flex items-center justify-center transition-all ${connectedCount > 0 ? 'bg-accent-green text-white shadow-lg shadow-accent-green/40' : 'bg-accent-blue/10 text-accent-blue'}`}>
            <Activity size={24} />
          </div>
        </div>

        <div className="flex-1 w-full px-4 space-y-6">
          <SidebarItem icon={Monitor} active={location.pathname === "/"} to="/" />
          <SidebarItem icon={Smartphone} active={location.pathname === "/devices"} to="/devices" />
          <SidebarItem icon={ScrollText} active={location.pathname === "/logs"} to="/logs" />
          <SidebarItem icon={Settings} active={location.pathname === "/settings"} to="/settings" />
        </div>
      </aside>

      <main className="flex-1 relative flex flex-col overflow-hidden">
        <div data-tauri-drag-region className="h-6 w-full shrink-0 flex items-center justify-between px-6 z-30" />

        <div className="flex-1 overflow-y-auto scrollbar-none pb-12">
          <Routes>
            <Route path="/" element={
              <Dashboard
                serverInfo={serverInfo}
                connectedCount={connectedCount}
                onRefresh={fetchData}
              />
            } />
            <Route path="/devices" element={
              <DevicesPage
                devices={devices}
                onRemoveDevice={handleRemoveDevice}
                onUpdateAlias={handleUpdateAlias}
              />
            } />
            <Route path="/logs" element={<LogPage logs={logs} />} />
            <Route path="/settings" element={
              <SettingsPage
                onRefresh={fetchData}
                currentVersion={currentVersion}
                updateStatus={updateStatus}
                onCheckUpdate={() => { manualCheckRef.current = true; setUpdateDialogDismissed(false); handleCheckUpdate(false); }}
              />
            } />
          </Routes>
        </div>

        {pairing && (
          <div className="absolute inset-0 z-50 flex items-center justify-center p-8 bg-bg-deep/80 backdrop-blur-xl animate-fade-in">
            <div className="glass-card w-full max-w-sm p-10 rounded-4xl text-center space-y-8 animate-scale-in border-accent-blue/40 border-2 shadow-[0_0_50px_rgba(59,130,246,0.3)]">
              {pairingSuccess ? (
                <>
                  <div className="flex flex-col items-center space-y-4 py-4">
                    <div className="w-20 h-20 bg-accent-green/10 rounded-full flex items-center justify-center text-accent-green">
                      <CheckCircle2 size={48} />
                    </div>
                    <h3 className="text-2xl font-black text-text-primary">配对成功</h3>
                    <p className="text-sm text-text-secondary">设备已通过安全认证，通信链路加密已生效</p>
                  </div>
                  <button
                    onClick={() => setPairing(null)}
                    className="w-full py-4 rounded-2xl bg-accent-green text-white hover:bg-accent-green/80 transition text-sm font-bold tracking-widest uppercase cursor-pointer"
                  >
                    我知道了
                  </button>
                </>
              ) : (
                <>
                  <div className="space-y-2">
                    <h3 className="text-2xl font-black text-text-primary">新设备配对</h3>
                    <p className="text-sm text-text-secondary">请在手机端输入下方验证码</p>
                  </div>
                  <div className="text-5xl font-black font-heading text-accent-blue tracking-widest py-6 bg-white/5 rounded-3xl">
                    {pairing.code}
                  </div>
                  <div className="space-y-1">
                    <p className="text-xs text-text-muted uppercase tracking-widest">申请设备</p>
                    <p className="text-lg font-bold text-text-primary">{pairing.device_name}</p>
                  </div>
                  <button
                    onClick={handleCancelPairing}
                    className="w-full py-4 rounded-2xl bg-white/5 hover:bg-white/10 transition text-sm font-bold tracking-widest uppercase cursor-pointer text-text-secondary"
                  >
                    取消配对
                  </button>
                </>
              )}
            </div>
          </div>
        )}

        {updateStatus === "available" && !updateDialogDismissed && (!updateSkipped || manualCheckRef.current) && (
          <div className="absolute inset-0 z-50 flex items-center justify-center p-8 bg-bg-deep/80 backdrop-blur-xl animate-fade-in">
            <div className="glass-card w-full max-w-md p-8 rounded-4xl space-y-6 animate-scale-in border-accent-blue/40 border-2 shadow-[0_0_50px_rgba(59,130,246,0.3)]">
              <div className="flex items-center gap-4">
                <div className="w-14 h-14 bg-accent-blue/10 rounded-2xl flex items-center justify-center text-accent-blue">
                  <Download size={28} />
                </div>
                <div>
                  <h3 className="text-xl font-black text-text-primary">发现新版本</h3>
                  <p className="text-sm text-accent-blue font-bold">v{latestVersion}</p>
                </div>
              </div>

              <div className="space-y-2">
                <p className="text-xs text-text-secondary">当前版本: v{currentVersion}</p>
                {releaseNotes && (
                  <div className="bg-bg-deep/50 rounded-2xl p-4 max-h-32 overflow-y-auto">
                    <p className="text-xs text-text-secondary whitespace-pre-wrap leading-relaxed">{releaseNotes}</p>
                  </div>
                )}
              </div>

              <div className="flex items-center gap-3 pt-2">
                <button
                  onClick={() => { manualCheckRef.current = false; setUpdateDialogDismissed(true); }}
                  className="flex-1 py-3 rounded-2xl text-sm font-bold bg-white/5 hover:bg-white/10 transition cursor-pointer text-text-secondary"
                >
                  取消
                </button>
                <button
                  onClick={() => { manualCheckRef.current = false; handleSkipVersion(); }}
                  className="flex-1 py-3 rounded-2xl text-sm font-bold bg-white/5 hover:bg-white/10 transition cursor-pointer text-text-secondary"
                >
                  跳过此版本
                </button>
                <button
                  disabled={!downloadUrl}
                  onClick={() => { manualCheckRef.current = false; handleOpenDownload(); setUpdateDialogDismissed(true); }}
                  className="flex-1 py-3 rounded-2xl text-sm font-bold bg-accent-green text-white hover:shadow-lg hover:shadow-accent-green/30 transition-all cursor-pointer disabled:opacity-50"
                >
                  前往下载
                </button>
              </div>
            </div>
          </div>
        )}
      </main>
    </div>
  );
}

export default function App() {
  return (
    <HashRouter>
      <ThemeProvider>
        <AppLayout />
      </ThemeProvider>
    </HashRouter>
  );
}
