import { useState, useEffect, useCallback, useRef, createContext, useContext, ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { HashRouter, Routes, Route, Link, useLocation } from "react-router-dom";
import {
  Settings, Moon, Monitor,
  Wifi, Activity, Smartphone, Power, Trash2, Edit2, ScrollText, CheckCircle2,
  Download, RefreshCw, Check, AlertCircle, Mic, MicOff, Volume2, FolderOpen, FileUp,
  Headphones, Camera, Square, Play, VolumeX
} from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

// ====== 类型定义 ======

// ====== 主题上下文 ======
type ThemeMode = 'system' | 'light' | 'dark';
interface ThemeContextType {
  theme: ThemeMode;
  setTheme: (t: ThemeMode) => void;
  currentTheme: 'light' | 'dark';
}
const ThemeContext = createContext<ThemeContextType>({
  theme: 'system', setTheme: () => { }, currentTheme: 'dark',
});

function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<ThemeMode>(() => (localStorage.getItem('theme') as ThemeMode) || 'system');
  const [currentTheme, setCurrentTheme] = useState<'light' | 'dark'>('dark');

  // 主题应用逻辑
  useEffect(() => {
    localStorage.setItem('theme', theme);
    const root = window.document.documentElement;

    // 首先移除所有相关类
    root.classList.remove('light', 'dark');

    const computeTheme = () => {
      if (theme === 'system') {
        return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
      }
      return theme;
    };

    const resolved = computeTheme();
    root.classList.add(resolved);
    setCurrentTheme(resolved as 'light' | 'dark');

    // 监听系统主题变化
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = () => {
      if (theme === 'system') {
        root.classList.remove('light', 'dark');
        const newResolved = mq.matches ? 'dark' : 'light';
        root.classList.add(newResolved);
        setCurrentTheme(newResolved as 'light' | 'dark');
      }
    };
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [theme]);

  return <ThemeContext.Provider value={{ theme, setTheme, currentTheme }}>{children}</ThemeContext.Provider>;
}

// ====== 组件列表 ======

interface SidebarItemProps {
  icon: any;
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

function formatBytes(n?: number) {
  if (!n || n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
  return `${(n / Math.pow(1024, i)).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

function Dashboard({ serverInfo, connectedCount, pairing, setPairing, pairingSuccess, voiceState, voiceMessage, voiceError, lastAsrText, currentVersion }: any) {
  const voiceLabel = voiceState === "connecting"
    ? "正在呼叫手机麦克风…"
    : voiceState === "listening"
      ? "手机正在录音（松开热键结束）"
      : voiceState === "processing"
        ? "正在识别语音…"
        : voiceState === "done"
          ? "已输入文字 ✓"
          : voiceState === "error"
            ? "语音输入失败"
            : voiceState === "warning"
              ? "手机未响应，请检查手机端"
              : "空闲（按住热键说话）";
  const voiceActive = voiceState !== "idle" && voiceState !== "error";
  return (
    <div className="flex flex-col h-full w-full max-w-4xl mx-auto relative z-10 px-8 py-6">
      {/* 页面标题 */}
      <div className="flex items-center justify-between mb-10">
        <div>
          <h1 className="text-4xl font-black font-heading tracking-tighter text-text-primary">运行状态</h1>
          <p className="text-text-secondary text-base">LocalType 服务正在后台运行</p>
          <p className="text-text-muted text-xs mt-1 font-mono">版本 v{currentVersion || "..."}</p>
        </div>
        <div className={`flex items-center gap-3 px-5 py-2 rounded-2xl bg-bg-card border border-border-subtle shadow-sm`}>
          <div className={`w-2.5 h-2.5 rounded-full ${connectedCount > 0 ? 'bg-accent-green animate-pulse shadow-[0_0_12px_rgba(34,197,94,0.6)]' : 'bg-text-muted'}`} />
          <span className="text-sm font-bold tracking-tight text-text-primary">
            {connectedCount > 0 ? "已连接通信中" : "空闲中"}
          </span>
        </div>
      </div>

      {/* 核心状态网格 - 2x2 或 4x1 */}
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-6 mb-10">
        <div className="glass-card p-6 rounded-4xl border-white/5 flex flex-col justify-between min-h-40">
          <div className="space-y-3">
            <div className="p-3 bg-accent-blue/10 rounded-2xl w-fit text-accent-blue"><Wifi size={24} /></div>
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
          <p className="text-2xl font-mono font-black text-text-primary">{serverInfo?.port || "..."}</p>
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

      {/* 语音输入状态 */}
      <div className="glass-card p-6 rounded-4xl mb-10 flex items-center justify-between gap-6">
        <div className="flex items-center gap-3 min-w-0">
          <div className={`p-3 rounded-2xl w-fit ${voiceError ? "bg-accent-destruct/15 text-accent-destruct" : voiceActive ? "bg-accent-blue/15 text-accent-blue" : "bg-white/5 text-text-primary"}`}>
            {voiceActive ? <Mic size={22} /> : voiceError ? <AlertCircle size={22} /> : <MicOff size={22} />}
          </div>
          <div className="min-w-0">
            <p className="text-sm font-bold text-text-secondary opacity-60 uppercase tracking-widest">语音输入</p>
            <p className="text-base font-bold text-text-primary truncate mt-1">{voiceLabel}</p>
            {voiceMessage ? (
              <p className={`text-xs truncate mt-1 ${voiceError ? "text-red-400" : "text-text-muted"}`}>{voiceMessage}</p>
            ) : lastAsrText ? (
              <p className="text-xs text-text-muted truncate mt-1">上次识别：{lastAsrText}</p>
            ) : (
              <p className="text-xs text-text-muted mt-1">手机端保持 App 运行（通知栏显示「语音待命」）后，电脑按住热键即可说话</p>
            )}
            <p className="text-[11px] text-text-muted mt-1">
              手机连接：{connectedCount > 0 ? `已连接 ${connectedCount} 台` : "未连接（按热键会提示失败）"}
            </p>
          </div>
        </div>
        {voiceActive && (
          <div className="flex items-center gap-2 text-accent-blue shrink-0">
            <span className="w-2 h-2 rounded-full bg-accent-blue animate-pulse" />
            <span className="text-xs font-bold tracking-widest uppercase">Live</span>
          </div>
        )}
      </div>

      {/* 底部留白 */}
      <div className="h-8" />

      {/* 浮动配对层 */}
      {pairing && (
        <div className="absolute inset-0 z-50 flex items-center justify-center p-8 bg-bg-deep/80 backdrop-blur-xl rounded-4xl animate-fade-in">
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
                  onClick={() => setPairing(null)}
                  className="w-full py-4 rounded-2xl bg-white/5 hover:bg-white/10 transition text-sm font-bold tracking-widest uppercase cursor-pointer text-text-secondary"
                >
                  取消配对
                </button>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function DevicesPage({ devices, onRemoveDevice, onUpdateAlias }: any) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [aliasBuffer, setAliasBuffer] = useState("");

  const handleStartEdit = (device: any) => {
    setEditingId(device.id);
    setAliasBuffer(device.alias || "");
  };

  const handleSaveEdit = async (id: string) => {
    await onUpdateAlias(id, aliasBuffer);
    setEditingId(null);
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
          {devices.map((device: any) => (
            <div key={device.id} className="glass-card p-6 rounded-3xl border-white/5 space-y-5 group relative overflow-hidden transition-all hover:border-white/10">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-3">
                  <div className={`p-2.5 rounded-xl relative ${device.current_ip ? 'bg-accent-green/10 text-accent-green' : 'bg-white/5 text-text-muted'}`}>
                    <Smartphone size={20} />
                    {/* 图标容器上的状态点 */}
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

              {/* 信息矩阵 (IP & 操作系统) */}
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
  const [networkInterfaces, setNetworkInterfaces] = useState<Array<{ name: string; ip: string }>>([]);
  const [discoveryInterface, setDiscoveryInterface] = useState("");
  const [saved, setSaved] = useState(false);
  const [interfaceSaved, setInterfaceSaved] = useState(false);
  const { theme, setTheme } = useContext(ThemeContext);

  // 语音输入配置
  const [voiceHotkey, setVoiceHotkey] = useState("Ctrl+Win+Alt");
  const [voiceMode, setVoiceMode] = useState("inject");
  const [audioDevice, setAudioDevice] = useState("");
  const [asrModelDir, setAsrModelDir] = useState("");
  const [audioOutputs, setAudioOutputs] = useState<string[]>([]);
  const [voiceSaved, setVoiceSaved] = useState(false);
  const [voiceStatus, setVoiceStatus] = useState<any>(null);
  const [modelProgress, setModelProgress] = useState<any>(null);
  const [downloading, setDownloading] = useState(false);
  const [capturing, setCapturing] = useState(false);
  const [voiceError, setVoiceError] = useState<string | null>(null);

  // 文件传输
  const [fileConfig, setFileConfig] = useState<any>(null);
  const [transfers, setTransfers] = useState<Array<any>>([]);
  const [fileError, setFileError] = useState<string | null>(null);
  const [sendingFile, setSendingFile] = useState(false);

  // 电脑声音共享（系统音频 → 手机）
  const [audioShare, setAudioShare] = useState<any>(null);
  const [audioShareBusy, setAudioShareBusy] = useState(false);
  const [audioShareError, setAudioShareError] = useState<string | null>(null);

  // 手机摄像头预览
  const [videoStatus, setVideoStatus] = useState<any>(null);
  const [showPreview, setShowPreview] = useState(false);

  // 远程控制（M5）：屏幕共享 / 手机投屏 / 电源与音量
  const [screenShare, setScreenShare] = useState<any>(null);
  const [screenBusy, setScreenBusy] = useState(false);
  const [screenError, setScreenError] = useState<string | null>(null);
  const [showPhoneCast, setShowPhoneCast] = useState(false);
  const [volume, setVolume] = useState<{ level: number; muted: boolean }>({ level: 50, muted: false });
  const [powerBusy, setPowerBusy] = useState<string | null>(null);
  const [powerError, setPowerError] = useState<string | null>(null);

  useEffect(() => {
    // 加载配置和网卡列表
    invoke<any>("get_app_config").then(cfg => {
      setDeviceName(cfg.device_name || "");
      setDiscoveryInterface(cfg.discovery_interface || "");
      setVoiceHotkey(cfg.voice_hotkey || "Ctrl+Win+Alt");
      setVoiceMode(cfg.voice_mode || "inject");
      setAudioDevice(cfg.audio_output_device || "");
      setAsrModelDir(cfg.asr_model_dir || "");
    });

    invoke<any>("get_network_interfaces").then(data => {
      setNetworkInterfaces(data.interfaces || []);
      if (typeof data.selected === 'string') {
        setDiscoveryInterface(data.selected);
      }
    });

    invoke<string[]>("list_audio_outputs").then(list => setAudioOutputs(list || [])).catch(() => { });
    invoke<any>("get_voice_status").then(s => setVoiceStatus(s)).catch(() => { });

    import("@tauri-apps/plugin-autostart").then(async (autostart) => {
      try { setAutoStart(await autostart.isEnabled()); } catch (e) { }
    });

    const unlistenModel = listen<any>("model-progress", (e) => {
      setModelProgress(e.payload);
    });
    // 热键捕获结果（由后端低级键盘钩子回传，可捕获 Win 键）
    const unlistenHotkey = listen<any>("hotkey-captured", (e) => {
      setCapturing(false);
      const hk = e.payload?.hotkey || "";
      if (hk) {
        setVoiceHotkey(hk);
        setVoiceError(null);
      } else {
        setVoiceError("未捕获到有效组合键，请重试");
      }
    });

    // 文件传输
    invoke<any>("get_file_config").then(c => setFileConfig(c)).catch(() => { });
    const unlistenFileProgress = listen<any>("file-progress", (e) => {
      const p = e.payload || {};
      setTransfers(prev => {
        const idx = prev.findIndex(t => t.transfer_id === p.transfer_id && t.direction === p.direction);
        if (idx === -1) {
          return [{ ...p, done: false }, ...prev].slice(0, 5);
        }
        const next = [...prev];
        next[idx] = { ...next[idx], ...p };
        return next;
      });
    });
    const unlistenFileReceived = listen<any>("file-received", (e) => {
      setFileError(null);
      setTransfers(prev => [{
        direction: "in", name: e.payload?.name, received: e.payload?.size,
        total: e.payload?.size, done: true, path: e.payload?.path, transfer_id: -Date.now(),
      }, ...prev].slice(0, 5));
    });
    const unlistenFileSent = listen<any>("file-sent", (e) => {
      setFileError(null);
      setTransfers(prev => [{
        direction: "out", name: e.payload?.name, received: e.payload?.size,
        total: e.payload?.size, done: true, transfer_id: -Date.now(),
      }, ...prev].slice(0, 5));
    });
    const unlistenFileError = listen<any>("file-error", (e) => {
      setFileError(e.payload?.message || "文件传输失败");
    });

    // 电脑声音共享 / 摄像头预览
    invoke<any>("get_audio_share_status").then(s => setAudioShare(s)).catch(() => { });
    invoke<any>("get_video_status").then(s => setVideoStatus(s)).catch(() => { });
    const unlistenAudioShare = listen<any>("audio-share-state", (e) => {
      setAudioShare(e.payload);
      if (e.payload?.error) setAudioShareError(e.payload.error);
    });
    const unlistenVideo = listen<any>("video-state", (e) => setVideoStatus(e.payload));

    // 远程控制
    invoke<any>("get_screen_status").then(s => setScreenShare(s)).catch(() => { });
    invoke<any>("get_system_volume").then(v => setVolume(v)).catch(() => { });
    const unlistenScreen = listen<any>("screen-state", (e) => {
      setScreenShare(e.payload);
      if (e.payload?.error) setScreenError(e.payload.error);
    });

    return () => {
      unlistenModel.then(f => f());
      unlistenHotkey.then(f => f());
      unlistenFileProgress.then(f => f());
      unlistenFileReceived.then(f => f());
      unlistenFileSent.then(f => f());
      unlistenFileError.then(f => f());
      unlistenAudioShare.then(f => f());
      unlistenVideo.then(f => f());
      unlistenScreen.then(f => f());
    };
  }, []);

  const openReceiveDir = async () => {
    try {
      await invoke("open_receive_dir");
    } catch (e) {
      setFileError("无法打开接收目录");
    }
  };

  const pickAndSendFile = async () => {
    setFileError(null);
    try {
      const selected: any = await openDialog({ multiple: false, directory: false, title: "选择要发送到手机的文件" });
      const path = typeof selected === "string" ? selected : Array.isArray(selected) ? selected[0] : null;
      if (!path) return;
      setSendingFile(true);
      await invoke("send_file_to_device", { path });
    } catch (e: any) {
      setFileError(String(e?.message || e));
    } finally {
      setSendingFile(false);
    }
  };

  const toggleAudioShare = async () => {
    setAudioShareError(null);
    setAudioShareBusy(true);
    try {
      if (audioShare?.active) {
        setAudioShare(await invoke<any>("stop_audio_share"));
      } else {
        setAudioShare(await invoke<any>("start_audio_share"));
      }
    } catch (e: any) {
      setAudioShareError(typeof e === "string" ? e : String(e?.message || e));
    } finally {
      setAudioShareBusy(false);
    }
  };

  const openVideoPreview = async () => {
    try {
      await invoke("open_video_preview");
    } catch (e) {
      console.error(e);
    }
  };

  // ====== 远程控制 ======
  const toggleScreenShare = async () => {
    setScreenError(null);
    setScreenBusy(true);
    try {
      if (screenShare?.active) {
        setScreenShare(await invoke<any>("stop_screen_share"));
      } else {
        setScreenShare(await invoke<any>("start_screen_share", { fps: 10, width: 1280 }));
      }
    } catch (e: any) {
      setScreenError(typeof e === "string" ? e : String(e?.message || e));
    } finally {
      setScreenBusy(false);
    }
  };

  const runPower = async (action: "sleep" | "hibernate" | "lock") => {
    setPowerBusy(action);
    setPowerError(null);
    try {
      await invoke(action === "sleep" ? "power_sleep" : action === "hibernate" ? "power_hibernate" : "power_lock");
    } catch (e: any) {
      setPowerError(typeof e === "string" ? e : String(e?.message || e));
    } finally {
      setPowerBusy(null);
    }
  };

  const changeVolume = async (level: number) => {
    setVolume(v => ({ ...v, level }));
    try {
      const res = await invoke<any>("set_system_volume", { level, mute: volume.muted });
      setVolume(res);
    } catch (e) {
      console.error(e);
    }
  };

  const toggleMute = async () => {
    try {
      const res = await invoke<any>("set_system_volume", { level: volume.level, mute: !volume.muted });
      setVolume(res);
    } catch (e) {
      console.error(e);
    }
  };

  const startHotkeyCapture = async () => {
    setVoiceError(null);
    setCapturing(true);
    try {
      await invoke("start_hotkey_capture");
      // 后端 8 秒超时保护，前端同步复位
      setTimeout(() => setCapturing(false), 9000);
    } catch (e) {
      setCapturing(false);
      setVoiceError("无法启动热键捕获");
    }
  };

  const handleVoiceSave = async () => {
    const parts = voiceHotkey.split("+").map(s => s.trim()).filter(Boolean);
    const modNames = ["ctrl", "control", "alt", "option", "win", "meta", "cmd", "super", "shift"];
    const mods = parts.filter(p => modNames.includes(p.toLowerCase()));
    const hasKey = parts.length > mods.length;
    if (parts.length === 0 || mods.length === 0 || (!hasKey && mods.length < 2)) {
      setVoiceError("热键需为「修饰键+主键」（如 Ctrl+Alt+Z）或两个以上修饰键（如 Ctrl+Win+Alt）");
      return;
    }
    try {
      const ok = await invoke<boolean>("update_voice_config", {
        voiceHotkey,
        mode: voiceMode,
        audioOutputDevice: audioDevice || null,
        asrModelDir: asrModelDir || null,
      });
      if (ok) {
        setVoiceSaved(true);
        setVoiceError(null);
        setTimeout(() => setVoiceSaved(false), 2000);
        invoke<any>("get_voice_status").then(s => setVoiceStatus(s)).catch(() => { });
      } else {
        setVoiceError("保存失败：热键格式无效（仅支持 Ctrl / Alt / Shift / Win + 单个字母/数字/F 键）");
      }
    } catch (e) {
      console.error(e);
      setVoiceError("保存失败，请查看日志");
    }
  };

  const handleDownloadModel = async () => {
    if (downloading) return;
    setDownloading(true);
    setModelProgress({ stage: "start", percent: 0 });
    try {
      await invoke("download_asr_model");
      setModelProgress({ stage: "done", percent: 100 });
      invoke<any>("get_voice_status").then(s => setVoiceStatus(s)).catch(() => { });
    } catch (e) {
      setModelProgress({ stage: "error", message: String(e) });
    } finally {
      setDownloading(false);
    }
  };

  const handleNameSave = async () => {
    try {
      await invoke("update_device_name", { name: deviceName });
      setSaved(true);
      onRefresh(); // 触发父组件刷新
      setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      console.error(e);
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
        {/* 设备显示名称 */}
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
              onChange={(e) => setDeviceName(e.target.value)}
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
        </div>

        {/* 发现响应网卡 */}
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

        {/* 语音输入 */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-purple/10 rounded-xl text-accent-purple"> <Mic size={20} /> </div>
            <div>
              <p className="text-sm font-bold">语音输入</p>
              <p className="text-xs text-text-secondary">按住热键调用手机麦克风，松开识别并注入</p>
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <span className="text-xs text-text-secondary">触发热键（修饰键+字母/数字/F 键，或 ≥2 修饰键）</span>
              <div className="flex gap-2">
                <input
                  value={voiceHotkey}
                  onChange={(e) => setVoiceHotkey(e.target.value)}
                  placeholder="Ctrl+Win+Alt"
                  className="w-full bg-bg-deep/50 border border-border-subtle rounded-xl px-4 py-2 text-sm focus:outline-none focus:border-accent-blue transition"
                />
                <button
                  onClick={startHotkeyCapture}
                  className={`shrink-0 px-3 py-2 rounded-xl text-xs font-bold transition-all cursor-pointer ${capturing ? 'bg-accent-blue text-white animate-pulse' : 'bg-white/10 text-text-primary hover:bg-white/15'}`}
                >
                  {capturing ? "请按组合键…" : "捕获"}
                </button>
              </div>
            </div>
            <label className="space-y-1">
              <span className="text-xs text-text-secondary">输出方式</span>
              <select
                value={voiceMode}
                onChange={(e) => setVoiceMode(e.target.value)}
                className="w-full bg-bg-deep/50 border border-border-subtle rounded-xl px-4 py-2 text-sm focus:outline-none focus:border-accent-blue transition cursor-pointer"
              >
                <option value="inject">识别为文字并注入</option>
                <option value="virtual_mic">虚拟麦克风</option>
                <option value="both">两者同时</option>
              </select>
            </label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-xs text-text-secondary">虚拟麦克风输出设备（需安装 VB-Cable）</span>
              <input
                list="audio-output-devices"
                value={audioDevice}
                onChange={(e) => setAudioDevice(e.target.value)}
                placeholder="留空自动匹配 CABLE Input"
                className="w-full bg-bg-deep/50 border border-border-subtle rounded-xl px-4 py-2 text-sm focus:outline-none focus:border-accent-blue transition"
              />
              <datalist id="audio-output-devices">
                {audioOutputs.map((name) => <option key={name} value={name} />)}
              </datalist>
            </label>
          </div>

          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 space-y-2">
            <div className="flex items-center justify-between gap-3">
              <div className="min-w-0">
                <p className="text-xs font-bold flex items-center gap-2">
                  <Volume2 size={14} /> 离线识别模型（中文）
                </p>
                <p className="text-[11px] text-text-muted truncate mt-1">
                  {voiceStatus?.asr_loaded ? "已加载" : "未加载"} · {asrModelDir || voiceStatus?.default_model || ""}
                </p>
              </div>
              <button
                onClick={handleDownloadModel}
                disabled={downloading}
                className={`flex items-center gap-2 px-4 py-2 rounded-xl text-xs font-bold transition-all cursor-pointer shrink-0 ${downloading ? 'bg-white/10 text-text-muted' : 'bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30'}`}
              >
                {downloading ? <RefreshCw size={14} className="animate-spin" /> : <Download size={14} />}
                {downloading ? "下载中" : "下载模型"}
              </button>
            </div>
            {modelProgress && (
              <div className="space-y-1">
                <div className="h-1.5 bg-white/10 rounded-full overflow-hidden">
                  <div
                    className="h-full bg-accent-blue transition-all"
                    style={{ width: `${modelProgress.stage === "download" ? (modelProgress.percent || 0) : modelProgress.stage === "done" ? 100 : 0}%` }}
                  />
                </div>
                <p className="text-[11px] text-text-muted">
                  {modelProgress.stage === "start" && "准备下载…"}
                  {modelProgress.stage === "download" && `下载中 ${modelProgress.percent || 0}%（${Math.round((modelProgress.downloaded || 0) / 1048576)}MB / ${Math.round((modelProgress.total || 0) / 1048576)}MB）`}
                  {modelProgress.stage === "extract" && "正在解压模型…"}
                  {modelProgress.stage === "done" && "模型已就绪，可直接使用"}
                  {modelProgress.stage === "error" && `下载失败：${modelProgress.message}`}
                </p>
              </div>
            )}
          </div>

          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <p className="text-[11px] text-text-muted">提示：组合里含 Win 时，Ctrl/Alt 按下后 Win 会被拦截，避免触发微信的 Ctrl+Win 热键。</p>
              {voiceError && <p className="text-[11px] text-red-400 mt-1">⚠ {voiceError}</p>}
            </div>
            <button
              onClick={handleVoiceSave}
              className={`px-4 py-2 rounded-xl text-xs font-bold transition-all cursor-pointer shrink-0 ${voiceSaved ? 'bg-accent-green text-white' : 'bg-white/10 text-text-primary hover:bg-white/15'}`}
            >
              {voiceSaved ? "已保存" : "保存语音设置"}
            </button>
          </div>
        </div>

        {/* 文件传输 */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"><FolderOpen size={20} /></div>
            <div>
              <p className="text-sm font-bold">文件传输</p>
              <p className="text-xs text-text-secondary">手机与电脑双向互传，支持断点续传与校验</p>
            </div>
          </div>

          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 space-y-2">
            <p className="text-[11px] text-text-muted">接收目录</p>
            <p className="text-xs font-mono break-all text-text-primary">{fileConfig?.receive_dir || "加载中…"}</p>
            <div className="flex flex-wrap gap-2 pt-1">
              <button
                onClick={openReceiveDir}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/10 text-xs font-bold hover:bg-white/15 transition cursor-pointer"
              >
                <FolderOpen size={13} /> 打开目录
              </button>
              <button
                onClick={pickAndSendFile}
                disabled={sendingFile}
                className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold transition cursor-pointer ${sendingFile ? "bg-white/10 text-text-muted" : "bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30"}`}
              >
                <FileUp size={13} /> {sendingFile ? "选择中…" : "选择文件发送到手机"}
              </button>
            </div>
          </div>

          {transfers.length > 0 && (
            <div className="space-y-2">
              {transfers.map((t, i) => {
                const percent = t.total ? Math.min(100, Math.round((t.received / t.total) * 100)) : 0;
                return (
                  <div key={`${t.transfer_id}-${t.direction}-${i}`} className="text-[11px]">
                    <div className="flex justify-between gap-2">
                      <span className="truncate text-text-primary">
                        {t.direction === "in" ? "接收" : "发送"} · {t.name || "-"}
                      </span>
                      <span className="text-text-muted shrink-0">
                        {formatBytes(t.received)} / {formatBytes(t.total)}{t.done ? " ✓" : ""}
                      </span>
                    </div>
                    <div className="h-1 bg-white/10 rounded-full overflow-hidden mt-1">
                      <div className="h-full bg-accent-blue transition-all" style={{ width: `${t.done ? 100 : percent}%` }} />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
          {fileError && <p className="text-[11px] text-red-400">⚠ {fileError}</p>}
        </div>

        {/* 电脑声音共享到手机 */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="p-2 bg-accent-purple/10 rounded-xl text-accent-purple"><Headphones size={20} /></div>
              <div>
                <p className="text-sm font-bold">共享电脑声音到手机</p>
                <p className="text-xs text-text-secondary">采集系统混音（WASAPI loopback）并实时推送到手机播放</p>
              </div>
            </div>
            <button
              onClick={toggleAudioShare}
              disabled={audioShareBusy}
              className={`flex items-center gap-2 px-4 py-2 rounded-xl text-xs font-bold transition cursor-pointer shrink-0 ${audioShareBusy ? "bg-white/10 text-text-muted" :
                audioShare?.active ? "bg-accent-destruct/90 text-white hover:bg-accent-destruct" :
                  "bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30"
                }`}
            >
              {audioShare?.active ? <Square size={13} /> : <Play size={13} />}
              {audioShareBusy ? "处理中…" : audioShare?.active ? "停止共享" : "开始共享"}
            </button>
          </div>
          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 text-[11px] text-text-muted space-y-1">
            <p>
              {audioShare?.active
                ? `正在共享 · ${audioShare.sample_rate || 0}Hz / ${audioShare.channels || 2} 声道 · 已发送 ${audioShare.frames || 0} 帧（${formatBytes(audioShare.bytes || 0)}）`
                : "未共享。手机端需保持已连接并调高媒体音量。"}
            </p>
            <p>提示：手机点「停止」不会影响电脑，电脑停止后手机会自动静音。</p>
            {audioShareError && <p className="text-red-400">⚠ {audioShareError}</p>}
          </div>
        </div>

        {/* 手机摄像头预览 */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="p-2 bg-accent-green/10 rounded-xl text-accent-green"><Camera size={20} /></div>
              <div>
                <p className="text-sm font-bold">手机摄像头预览</p>
                <p className="text-xs text-text-secondary">手机在「设置 → 摄像头推流」开启后，这里实时查看画面</p>
              </div>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <button
                onClick={() => setShowPreview(v => !v)}
                className={`px-3 py-2 rounded-xl text-xs font-bold transition cursor-pointer ${showPreview ? "bg-white/10 text-text-primary hover:bg-white/15" : "bg-accent-green text-white hover:shadow-lg hover:shadow-accent-green/30"}`}
              >
                {showPreview ? "隐藏画面" : "显示画面"}
              </button>
              <button
                onClick={openVideoPreview}
                className="px-3 py-2 rounded-xl text-xs font-bold bg-white/10 text-text-primary hover:bg-white/15 transition cursor-pointer"
              >
                浏览器打开
              </button>
            </div>
          </div>

          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 space-y-2">
            <p className="text-[11px] text-text-muted">
              {videoStatus?.server_ready === false
                ? "预览服务未启动：端口 8766 可能被占用"
                : videoStatus?.streaming
                  ? `接收中 · ${videoStatus.frames || 0} 帧 · 最近 ${formatBytes((videoStatus.bytes || 0) / Math.max(1, videoStatus.frames || 1))}/帧`
                  : "等待手机推流…（预览地址 " + (videoStatus?.url || "http://127.0.0.1:8766/stream") + "）"}
            </p>
            {showPreview && (
              <div className="rounded-xl overflow-hidden bg-black/60 border border-border-subtle">
                <img
                  src="http://127.0.0.1:8766/stream"
                  alt="手机摄像头预览"
                  className="w-full h-auto block"
                />
              </div>
            )}
          </div>
        </div>

        {/* 手机远程控制电脑（屏幕 + 触控） */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"><Monitor size={20} /></div>
              <div>
                <p className="text-sm font-bold">手机远程控制电脑</p>
                <p className="text-xs text-text-secondary">把电脑屏幕实时推给手机（JPEG），手机可触摸操作鼠标键盘</p>
              </div>
            </div>
            <button
              onClick={toggleScreenShare}
              disabled={screenBusy}
              className={`flex items-center gap-2 px-4 py-2 rounded-xl text-xs font-bold transition cursor-pointer shrink-0 ${screenBusy ? "bg-white/10 text-text-muted" :
                screenShare?.active ? "bg-accent-destruct/90 text-white hover:bg-accent-destruct" :
                  "bg-accent-blue text-white hover:shadow-lg hover:shadow-accent-blue/30"
                }`}
            >
              {screenShare?.active ? <Square size={13} /> : <Play size={13} />}
              {screenBusy ? "处理中…" : screenShare?.active ? "停止共享" : "开始共享"}
            </button>
          </div>
          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 text-[11px] text-text-muted space-y-1">
            <p>
              {screenShare?.active
                ? `正在共享 · ${screenShare.width || 0}x${screenShare.height || 0} @${screenShare.fps || 0}fps · 已发送 ${screenShare.frames || 0} 帧（${formatBytes(screenShare.bytes || 0)}）`
                : "未共享。手机端在「设置 → 远程控制」里也能点「查看电脑屏幕」。"}
            </p>
            <p>提示：锁屏 / UAC 安全桌面抓不到画面；触控操作会直接作用在当前前台窗口。</p>
            {screenError && <p className="text-red-400">⚠ {screenError}</p>}
          </div>
        </div>

        {/* 手机投屏预览（手机屏幕 → 电脑） */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="p-2 bg-accent-purple/10 rounded-xl text-accent-purple"><Smartphone size={20} /></div>
              <div>
                <p className="text-sm font-bold">手机投屏预览</p>
                <p className="text-xs text-text-secondary">手机在「设置 → 远程控制 → 手机投屏到电脑」开启后，这里查看画面</p>
              </div>
            </div>
            <button
              onClick={() => setShowPhoneCast(v => !v)}
              className={`px-3 py-2 rounded-xl text-xs font-bold transition cursor-pointer shrink-0 ${showPhoneCast ? "bg-white/10 text-text-primary hover:bg-white/15" : "bg-accent-purple text-white hover:shadow-lg hover:shadow-accent-purple/30"}`}
            >
              {showPhoneCast ? "隐藏画面" : "显示画面"}
            </button>
          </div>
          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 space-y-2">
            <p className="text-[11px] text-text-muted">
              {videoStatus?.server_ready === false
                ? "预览服务未启动：端口 8766 可能被占用"
                : videoStatus?.phone_streaming
                  ? `接收中 · ${videoStatus.phone_frames || 0} 帧 · 最近 ${formatBytes((videoStatus.phone_bytes || 0) / Math.max(1, videoStatus.phone_frames || 1))}/帧`
                  : "等待手机投屏…（预览地址 " + (videoStatus?.phone_url || "http://127.0.0.1:8766/phone") + "）"}
            </p>
            {showPhoneCast && (
              <div className="rounded-xl overflow-hidden bg-black/60 border border-border-subtle">
                <img
                  src="http://127.0.0.1:8766/phone"
                  alt="手机投屏预览"
                  className="w-full h-auto block"
                />
              </div>
            )}
          </div>
        </div>

        {/* 电源与音量 */}
        <div className="p-6 space-y-4 hover:bg-white/5 transition">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="p-2 bg-accent-destruct/10 rounded-xl text-accent-destruct"><Power size={20} /></div>
              <div>
                <p className="text-sm font-bold">电源与音量</p>
                <p className="text-xs text-text-secondary">电脑进入睡眠/休眠或锁屏；手机端也可远程操作</p>
              </div>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              {([["sleep", "睡眠"], ["hibernate", "休眠"], ["lock", "锁屏"]] as const).map(([action, label]) => (
                <button
                  key={action}
                  onClick={() => runPower(action)}
                  disabled={powerBusy !== null}
                  className="px-3 py-2 rounded-xl text-xs font-bold bg-white/10 text-text-primary hover:bg-white/15 transition cursor-pointer disabled:opacity-50"
                >
                  {powerBusy === action ? "…" : label}
                </button>
              ))}
            </div>
          </div>
          <div className="rounded-2xl bg-bg-deep/40 border border-border-subtle p-4 space-y-2">
            <div className="flex items-center gap-3">
              <button onClick={toggleMute} className="text-text-muted hover:text-text-primary transition cursor-pointer">
                {volume.muted ? <VolumeX size={16} /> : <Volume2 size={16} />}
              </button>
              <input
                type="range"
                min={0}
                max={100}
                value={Math.round((volume.level || 0) * 100)}
                onChange={(e) => changeVolume(Number(e.target.value))}
                className="flex-1 accent-accent-blue"
              />
              <span className="text-[11px] text-text-muted w-10 text-right">
                {Math.round((volume.level || 0) * 100)}%
              </span>
            </div>
            <p className="text-[11px] text-text-muted">只做睡眠/休眠/锁屏，不做关机与注销（手机端操作有 3 秒倒计时确认）。</p>
            {powerError && <p className="text-red-400">⚠ {powerError}</p>}
          </div>
        </div>

        {/* 外观设置 */}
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

        {/* 开机自启 */}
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

        {/* 检查更新 */}
        <div className="p-6 flex items-center justify-between hover:bg-white/5 transition">
          <div className="flex items-center gap-3">
            <div className="p-2 bg-accent-blue/10 rounded-xl text-accent-blue"> <Download size={20} /> </div>
            <div>
              <p className="text-sm font-bold">检查更新（手动）</p>
              <p className="text-xs text-text-secondary">当前版本: v{currentVersion} · 已关闭自动更新，仅点击时检查</p>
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
  )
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
  const [serverInfo, setServerInfo] = useState<any>(null);
  const [connectedCount, setConnectedCount] = useState(0);
  const [devices, setDevices] = useState<any[]>([]);
  const [pairing, setPairing] = useState<any>(null);
  const [pairingSuccess, setPairingSuccess] = useState(false);
  const [logs, setLogs] = useState<string[]>([]);
  const [voiceState, setVoiceState] = useState<string>("idle");
  const [voiceMessage, setVoiceMessage] = useState<string>("");
  const [voiceError, setVoiceError] = useState<string>("");
  const [lastAsrText, setLastAsrText] = useState<string>("");
  const [toast, setToast] = useState<{ text: string; ok: boolean } | null>(null);
  const toastTimer = useRef<number | null>(null);
  const location = useLocation();

  // 顶部/底部短提示：语音成功与失败都要让用户看到
  const showToast = useCallback((text: string, ok: boolean) => {
    setToast({ text, ok });
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), ok ? 3500 : 6000);
  }, []);

  // Update state (lifted from SettingsPage)
  const [currentVersion, setCurrentVersion] = useState("");
  const [latestVersion, setLatestVersion] = useState("");
  const [updateStatus, setUpdateStatus] = useState<"idle" | "checking" | "available" | "up-to-date" | "error">("idle");
  const [releaseNotes, setReleaseNotes] = useState("");
  const [downloadUrl, setDownloadUrl] = useState("");
  const [updateSkipped, setUpdateSkipped] = useState(false);
  const [updateDialogDismissed, setUpdateDialogDismissed] = useState(false);
  const manualCheckRef = useRef(false);

  const addLog = useCallback((msg: string) => {
    const time = new Date().toLocaleTimeString();
    setLogs(prev => [`[${time}] ${msg}`, ...prev].slice(0, 100));
  }, []);

  const fetchData = useCallback(async () => {
    try {
      setServerInfo(await invoke("get_server_info"));
      setDevices(await invoke("get_devices"));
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

  const handleCheckUpdate = async (silent = false) => {
    if (updateStatus === "checking") return;
    setUpdateStatus("checking");
    try {
      const result = await invoke<any>("check_for_updates");
      if (result.available) {
        setUpdateStatus("available");
        setLatestVersion(result.latest_version);
        setReleaseNotes(result.release_notes || "");
        setDownloadUrl(result.download_url || "");
        setUpdateSkipped(result.skipped || false);
      } else {
        setUpdateStatus("up-to-date");
      }
    } catch (e) {
      if (!silent) setUpdateStatus("error");
      else setUpdateStatus("idle");
    }
  };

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
    // 不自动检查更新：本项目为自行分发的开源版本，更新接口仅保留手动使用
    const listeners = [
      listen<any>("status-changed", (e) => {
        addLog(e.payload.text);
      }),
      listen<any>("connection-changed", (e) => {
        setConnectedCount(e.payload.count);
        fetchData();
        addLog(e.payload.count > 0 ? "新设备已建立 WebSocket 会话" : "会话已断开");
      }),
      listen<any>("pairing-requested", (e) => {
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
      listen<any>("voice-state", (e) => {
        const state = e.payload.state || "idle";
        const msg = e.payload.message || "";
        setVoiceState(state);
        setVoiceMessage(msg);
        if (state === "error") {
          setVoiceError(msg);
          showToast(msg, false);
        } else if (state !== "warning") {
          setVoiceError("");
        }
        if (msg) addLog(`语音：${msg}`);
        // 结束态 8 秒后回落到空闲，避免一直显示上一次结果
        if (state === "done" || state === "error") {
          window.setTimeout(() => {
            setVoiceState(prev => (prev === state ? "idle" : prev));
          }, 8000);
        }
      }),
      listen<any>("asr-result", (e) => {
        const text = e.payload.text || "";
        setLastAsrText(text);
        showToast(`已输入：${text}`, true);
        addLog(`语音识别：${text}`);
      }),
      listen<any>("voice-error", (e) => {
        const msg = e.payload.message || "语音输入失败";
        setVoiceError(msg);
        addLog(`语音错误：${msg}`);
      })
    ];
    return () => { listeners.forEach(l => l.then(f => f())); };
  }, [fetchData, showToast]);

  // 简洁的应用布局，不强制圆角或边框
  return (
    <div className="flex w-screen h-screen bg-bg-deep text-text-primary select-none overflow-hidden">
      {/* 侧边栏 */}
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

      {/* 主内容区 */}
      <main className="flex-1 relative flex flex-col overflow-hidden">
        {/* 窗口拖拽区域 - 顶栏 */}
        <div data-tauri-drag-region className="h-6 w-full shrink-0 flex items-center justify-between px-6 z-30">
        </div>

        <div className="flex-1 overflow-y-auto scrollbar-none pb-12">
          <Routes>
            <Route path="/" element={
              <Dashboard
                serverInfo={serverInfo}
                connectedCount={connectedCount}
                devices={devices}
                pairing={pairing}
                setPairing={setPairing}
                pairingSuccess={pairingSuccess}
                voiceState={voiceState}
                voiceMessage={voiceMessage}
                voiceError={voiceError}
                lastAsrText={lastAsrText}
                currentVersion={currentVersion}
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

        {/* 更新弹窗 */}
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
                  onClick={() => { manualCheckRef.current = false; handleOpenDownload(); setUpdateDialogDismissed(true); }}
                  className="flex-1 py-3 rounded-2xl text-sm font-bold bg-accent-green text-white hover:shadow-lg hover:shadow-accent-green/30 transition-all cursor-pointer"
                >
                  前往下载
                </button>
              </div>
            </div>
          </div>
        )}

        {/* 语音输入全局提示：成功/失败都能在界面看到 */}
        {toast && (
          <div className="absolute bottom-6 left-1/2 -translate-x-1/2 z-50 max-w-[80%] animate-fade-in">
            <div className={`flex items-center gap-3 px-5 py-3 rounded-2xl shadow-xl border backdrop-blur-xl ${toast.ok
              ? "bg-accent-green/15 border-accent-green/40 text-text-primary"
              : "bg-accent-destruct/15 border-accent-destruct/40 text-text-primary"
              }`}>
              {toast.ok ? <CheckCircle2 size={18} className="text-accent-green shrink-0" /> : <AlertCircle size={18} className="text-accent-destruct shrink-0" />}
              <span className="text-sm font-bold truncate">{toast.text}</span>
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
