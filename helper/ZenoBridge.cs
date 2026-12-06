// Helper Windows untuk Zenopod (pengganti bridge.ps1, ±10–30 MB vs ±100 MB PowerShell).
// Dikompilasi dengan compiler C# bawaan Windows (.NET Framework 4, C# 5): lihat scripts/build-helper.ps1.
// Protokol sama dengan bridge.ps1: satu baris JSON per pesan ke stdout, perintah satu baris per stdin.
// Pesan: media | notifications | icon | quick | bluetooth | usb | privacy | ocr | voices | speech |
//        typing | locks | foreground | net | presenting | meet
// Perintah: toggle | next | prev | seek <ms> | refresh | dismiss <id> | clear | eject <E:> | wallpaper <file> |
//           voices | speak <id> <b64> | ocr <id> <file> | quick <apa> <nilai> | meet <app> <camera|mic|show>

using System;
using System.Collections.Generic;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Management;
using System.Net.NetworkInformation;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Web.Script.Serialization;
using Microsoft.Win32;
using Windows.Devices.Bluetooth;
using Windows.Devices.Enumeration;
using Windows.Devices.Radios;
using Windows.Foundation;
using Windows.Graphics.Imaging;
using Windows.Media.Control;
using Windows.Media.Ocr;
using Windows.Media.SpeechSynthesis;
using Windows.Storage;
using Windows.Storage.Streams;
using Windows.UI.Notifications;
using Windows.UI.Notifications.Management;

static class Bridge {
  static readonly JavaScriptSerializer Json = new JavaScriptSerializer { MaxJsonLength = int.MaxValue };
  static readonly object OutLock = new object();
  static Stream stdout;

  static Dictionary<string, object> Msg(string type) {
    return new Dictionary<string, object> { { "type", type } };
  }

  static void Send(Dictionary<string, object> message) {
    byte[] bytes = new UTF8Encoding(false).GetBytes(Json.Serialize(message) + "\n");
    lock (OutLock) {
      stdout.Write(bytes, 0, bytes.Length);
      stdout.Flush();
    }
  }

  static void Log(string text) {
    try { Console.Error.WriteLine(text); } catch { }
  }

  // Tunggu operasi WinRT (tanpa AsTask, yang butuh Windows.winmd dari SDK).
  static T Await<T>(IAsyncOperation<T> op) {
    while (op.Status == AsyncStatus.Started) Thread.Sleep(5);
    return op.GetResults();
  }

  static byte[] ReadAll(IRandomAccessStream stream) {
    var size = (uint)stream.Size;
    var reader = new DataReader(stream.GetInputStreamAt(0));
    Await(reader.LoadAsync(size));
    var bytes = new byte[size];
    reader.ReadBytes(bytes);
    reader.DetachStream();
    return bytes;
  }

  static string ReadImage(IRandomAccessStreamReference reference) {
    if (reference == null) return null;
    try {
      using (var stream = Await(reference.OpenReadAsync())) {
        string type = string.IsNullOrEmpty(stream.ContentType) ? "image/png" : stream.ContentType;
        return "data:" + type + ";base64," + Convert.ToBase64String(ReadAll(stream));
      }
    } catch { return null; }
  }

  static long UnixMs(DateTimeOffset t) { return (long)(t - new DateTimeOffset(1970, 1, 1, 0, 0, 0, TimeSpan.Zero)).TotalMilliseconds; }

  // ---------- Musik ----------
  static GlobalSystemMediaTransportControlsSessionManager manager;
  static string lastMediaKey, lastArt;
  static int artTries;

  static void EmitMedia(bool force) {
    var session = manager.GetCurrentSession();
    if (session == null) {
      if (force || lastMediaKey != "none") {
        lastMediaKey = "none";
        var m = Msg("media");
        m["playing"] = false;
        m["title"] = null;
        Send(m);
      }
      return;
    }
    var props = Await(session.TryGetMediaPropertiesAsync());
    string status = session.GetPlaybackInfo().PlaybackStatus.ToString();
    var timeline = session.GetTimelineProperties();
    long duration = (long)Math.Round((timeline.EndTime - timeline.StartTime).TotalMilliseconds);
    string trackKey = session.SourceAppUserModelId + "|" + props.Title + "|" + props.Artist;
    string key = trackKey + "|" + status + "|" + timeline.LastUpdatedTime.Ticks + "|" + duration;
    bool sameTrack = lastMediaKey != null && lastMediaKey.StartsWith(trackKey + "|");
    // Sampul kadang baru tersedia beberapa detik setelah lagu berganti: coba lagi beberapa kali.
    bool retryArt = sameTrack && lastArt == null && artTries < 6;
    if (!force && key == lastMediaKey && !retryArt) return;
    if (!sameTrack || force || retryArt) {
      artTries = sameTrack ? artTries + 1 : 0;
      lastArt = ReadImage(props.Thumbnail);
      if (retryArt && !force && key == lastMediaKey && lastArt == null) return;
    }
    lastMediaKey = key;
    var msg = Msg("media");
    msg["app"] = session.SourceAppUserModelId;
    msg["title"] = props.Title;
    msg["artist"] = props.Artist;
    msg["playing"] = status == "Playing";
    msg["status"] = status;
    msg["art"] = lastArt;
    msg["duration"] = duration > 0 ? (object)duration : null;
    msg["position"] = duration > 0 ? (object)(long)Math.Round(timeline.Position.TotalMilliseconds) : null;
    msg["positionAt"] = duration > 0 ? (object)UnixMs(timeline.LastUpdatedTime) : null;
    Send(msg);
  }

  static void MediaCommand(string cmd, string arg) {
    var session = manager.GetCurrentSession();
    if (session == null) return;
    if (cmd == "toggle") Await(session.TryTogglePlayPauseAsync());
    else if (cmd == "next") Await(session.TrySkipNextAsync());
    else if (cmd == "prev") Await(session.TrySkipPreviousAsync());
    else if (cmd == "seek") {
      Await(session.TryChangePlaybackPositionAsync(long.Parse(arg) * 10000));
      Thread.Sleep(150);
      EmitMedia(true);
    }
  }

  // ---------- Notifikasi ----------
  static UserNotificationListener listener;
  static string lastIds;
  static readonly HashSet<string> sentIcons = new HashSet<string>();

  static void InitNotifications() {
    try {
      listener = UserNotificationListener.Current;
      var access = Await(listener.RequestAccessAsync());
      if (access != UserNotificationListenerAccessStatus.Allowed) {
        var m = Msg("notifications");
        m["access"] = access.ToString();
        m["items"] = new object[0];
        Send(m);
        listener = null;
      }
    } catch { listener = null; }
  }

  static void EmitNotifications(bool force) {
    if (listener == null) return;
    var list = Await(listener.GetNotificationsAsync(NotificationKinds.Toast));
    string ids = string.Join(",", list.Select(n => n.Id.ToString()));
    if (!force && ids == lastIds) return;
    lastIds = ids;
    var items = new List<object>();
    foreach (var n in list.Skip(Math.Max(0, list.Count - 30))) {
      var app = n.AppInfo;
      string appId = app.AppUserModelId;
      if (!string.IsNullOrEmpty(appId) && sentIcons.Add(appId)) {
        string icon = null;
        try { icon = ReadImage(app.DisplayInfo.GetLogo(new Size(64, 64))); } catch { }
        if (icon != null) {
          var im = Msg("icon");
          im["app"] = appId;
          im["data"] = icon;
          Send(im);
        }
      }
      var texts = new List<string>();
      var binding = n.Notification.Visual.GetBinding(KnownNotificationBindings.ToastGeneric);
      if (binding != null) foreach (var t in binding.GetTextElements()) texts.Add(t.Text);
      items.Add(new Dictionary<string, object> {
        { "id", n.Id },
        { "app", appId },
        { "appName", app.DisplayInfo.DisplayName },
        { "title", texts.Count > 0 ? texts[0] : "" },
        { "body", texts.Count > 1 ? string.Join("\n", texts.Skip(1)) : "" },
        { "time", UnixMs(n.CreationTime) },
      });
    }
    var msg = Msg("notifications");
    msg["access"] = "Allowed";
    msg["items"] = items;
    Send(msg);
  }

  // ClearNotifications() kadang tidak berbuat apa-apa untuk aplikasi desktop: hapus satu per satu juga.
  static void ClearNotifications() {
    if (listener == null) return;
    try { listener.ClearNotifications(); } catch (Exception e) { Log("clear: " + e.Message); }
    foreach (var n in Await(listener.GetNotificationsAsync(NotificationKinds.Toast))) {
      try { listener.RemoveNotification(n.Id); } catch (Exception e) { Log("remove " + n.Id + ": " + e.Message); }
    }
    EmitNotifications(true);
  }

  // ---------- Kontrol cepat: volume, kecerahan, Wi-Fi, Bluetooth ----------
  static bool radioAccess;
  static string lastQuick, lastVolume;

  static IReadOnlyList<Radio> Radios() {
    if (!radioAccess) return new List<Radio>();
    return Await(Radio.GetRadiosAsync());
  }

  static int? Brightness() {
    try {
      using (var s = new ManagementObjectSearcher(@"root\WMI", "SELECT CurrentBrightness FROM WmiMonitorBrightness")) {
        foreach (ManagementObject o in s.Get()) return Convert.ToInt32(o["CurrentBrightness"]);
      }
    } catch { }
    return null;
  }

  static void EmitQuick(bool force) {
    var state = Msg("quick");
    object volume = null, muted = null, mic = null, wifi = null, bt = null;
    try { volume = (int)Math.Round(Audio.Volume * 100); muted = Audio.Mute; } catch { }
    try { mic = Audio.MicMute; } catch { }
    int? brightness = Brightness();
    try {
      foreach (var r in Radios()) {
        if (r.Kind == RadioKind.WiFi) wifi = r.State.ToString();
        if (r.Kind == RadioKind.Bluetooth) bt = r.State.ToString();
      }
    } catch { }
    state["volume"] = volume;
    state["muted"] = muted;
    state["micMuted"] = mic;
    state["brightness"] = brightness.HasValue ? (object)brightness.Value : null;
    state["wifi"] = wifi;
    state["bluetooth"] = bt;
    string key = volume + "|" + muted + "|" + mic + "|" + brightness + "|" + wifi + "|" + bt;
    if (!force && key == lastQuick) return;
    lastQuick = key;
    Send(state);
  }

  static void SetQuick(string what, string value) {
    if (what == "volume") {
      Audio.Volume = (float)(Math.Max(0, Math.Min(100, double.Parse(value, System.Globalization.CultureInfo.InvariantCulture))) / 100);
      if (Audio.Mute) Audio.Mute = false;
    } else if (what == "mute") {
      Audio.Mute = value == "toggle" ? !Audio.Mute : value == "1";
    } else if (what == "micmute") {
      Audio.MicMute = value == "toggle" ? !Audio.MicMute : value == "1";
    } else if (what == "brightness") {
      byte level = (byte)Math.Max(0, Math.Min(100, double.Parse(value, System.Globalization.CultureInfo.InvariantCulture)));
      using (var s = new ManagementObjectSearcher(@"root\WMI", "SELECT * FROM WmiMonitorBrightnessMethods")) {
        foreach (ManagementObject o in s.Get()) o.InvokeMethod("WmiSetBrightness", new object[] { (uint)1, level });
      }
    } else if (what == "wifi" || what == "bluetooth") {
      var kind = what == "wifi" ? RadioKind.WiFi : RadioKind.Bluetooth;
      var target = value == "on" ? RadioState.On : RadioState.Off;
      foreach (var r in Radios()) if (r.Kind == kind) Await(r.SetStateAsync(target));
    }
  }

  // Volume berubah dari luar (tombol keyboard, mixer) → kirim kondisi lengkap saat itu juga.
  static void CheckVolume() {
    string v = (int)Math.Round(Audio.Volume * 100) + "|" + Audio.Mute;
    if (lastVolume != null && v != lastVolume) EmitQuick(false);
    lastVolume = v;
  }

  // Kecerahan berubah (tombol Fn, slider Windows): event WMI.
  static volatile bool brightnessChanged;
  static ManagementEventWatcher brightnessWatcher;
  static void WatchBrightness() {
    try {
      brightnessWatcher = new ManagementEventWatcher(new ManagementScope(@"root\WMI"), new EventQuery("SELECT * FROM WmiMonitorBrightnessEvent"));
      brightnessWatcher.EventArrived += (s, e) => brightnessChanged = true;
      brightnessWatcher.Start();
    } catch { brightnessWatcher = null; }
  }

  // ---------- Bluetooth ----------
  static string lastBluetooth;
  static readonly Dictionary<string, string> btKinds = new Dictionary<string, string>();
  const string BtBatteryKey = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

  static string BluetoothKind(string id) {
    string kind;
    if (btKinds.TryGetValue(id, out kind)) return kind;
    kind = "other";
    try {
      var device = Await(BluetoothDevice.FromIdAsync(id));
      if (device != null) {
        var major = device.ClassOfDevice.MajorClass;
        if (major == BluetoothMajorClass.AudioVideo) kind = "audio";
        else if (major == BluetoothMajorClass.Peripheral) kind = "input";
        else if (major == BluetoothMajorClass.Phone) kind = "phone";
        device.Dispose();
      }
    } catch { }
    btKinds[id] = kind;
    return kind;
  }

  static string Prop(DeviceInformation d, params string[] keys) {
    foreach (var k in keys) {
      object v;
      if (d.Properties.TryGetValue(k, out v) && v != null) return v.ToString().ToLowerInvariant();
    }
    return null;
  }

  static Dictionary<string, int> BluetoothBatteries() {
    var map = new Dictionary<string, int>();
    try {
      string sel = "System.Devices.DeviceInstanceId:~<\"BTHENUM\\\" OR System.Devices.DeviceInstanceId:~<\"BTHLE\\\"";
      var list = Await(DeviceInformation.FindAllAsync(sel, new[] { BtBatteryKey, "System.Devices.ContainerId" }, DeviceInformationKind.Device));
      foreach (var d in list) {
        object level;
        string container = Prop(d, "System.Devices.ContainerId");
        if (container != null && d.Properties.TryGetValue(BtBatteryKey, out level) && level != null) map[container] = Convert.ToInt32(level);
      }
    } catch { }
    return map;
  }

  static void EmitBluetooth(bool force) {
    var devices = new List<Dictionary<string, object>>();
    var batteries = BluetoothBatteries();
    var selectors = new[] {
      Tuple.Create(BluetoothDevice.GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus.Connected), true),
      Tuple.Create(Windows.Devices.Bluetooth.BluetoothLEDevice.GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus.Connected), false),
    };
    foreach (var pair in selectors) {
      var list = Await(DeviceInformation.FindAllAsync(pair.Item1, new[] { "System.Devices.ContainerId", "System.Devices.Aep.ContainerId" }));
      foreach (var d in list) {
        if (string.IsNullOrEmpty(d.Name)) continue;
        string container = Prop(d, "System.Devices.ContainerId", "System.Devices.Aep.ContainerId");
        int level;
        object battery = container != null && batteries.TryGetValue(container, out level) ? (object)level : null;
        devices.Add(new Dictionary<string, object> { { "id", d.Id }, { "name", d.Name }, { "kind", pair.Item2 ? BluetoothKind(d.Id) : "other" }, { "battery", battery } });
      }
    }
    string key = string.Join(",", devices.Select(d => d["id"] + "=" + d["battery"]).OrderBy(s => s, StringComparer.Ordinal));
    if (!force && key == lastBluetooth) return;
    lastBluetooth = key;
    var msg = Msg("bluetooth");
    msg["devices"] = devices;
    Send(msg);
  }

  // ---------- USB & drive ----------
  const string UsbSelector = "System.Devices.InterfaceClassGuid:=\"{A5DCBF10-6530-11D2-901F-00C04FB951ED}\" AND System.Devices.InterfaceEnabled:=System.StructuredQueryType.Boolean#True";
  const string RootContainer = "00000000-0000-0000-ffff-ffffffffffff";
  static string lastUsb;
  static readonly Dictionary<string, string> usbKinds = new Dictionary<string, string>();
  static readonly string[][] UsbClasses = {
    new[] { "4d36e967-e325-11ce-bfc1-08002be10318", "storage" },
    new[] { "eec5ad98-8080-425f-922a-dabf3de3f69a", "phone" },
    new[] { "ca3e7ab9-b4c3-4ae6-8251-579ef933890f", "camera" },
    new[] { "6bdd1fc6-810f-11d0-bec7-08002be2092f", "camera" },
    new[] { "c166523c-fe0c-4a94-a586-f1a80cfbbf3e", "audio" },
    new[] { "4d36e96c-e325-11ce-bfc1-08002be10318", "audio" },
    new[] { "4d36e96f-e325-11ce-bfc1-08002be10318", "mouse" },
    new[] { "4d36e96b-e325-11ce-bfc1-08002be10318", "keyboard" },
    new[] { "4d36e972-e325-11ce-bfc1-08002be10318", "network" },
    new[] { "4d36e978-e325-11ce-bfc1-08002be10318", "serial" },
    new[] { "4d36e979-e325-11ce-bfc1-08002be10318", "printer" },
  };

  static string UsbKind(string container) {
    string kind;
    if (usbKinds.TryGetValue(container, out kind)) return kind;
    kind = "other";
    try {
      var list = Await(DeviceInformation.FindAllAsync("System.Devices.ContainerId:=\"{" + container + "}\"", new[] { "System.Devices.ClassGuid" }, DeviceInformationKind.Device));
      var found = new HashSet<string>();
      foreach (var d in list) { string g = Prop(d, "System.Devices.ClassGuid"); if (g != null) found.Add(g.Trim('{', '}')); }
      foreach (var c in UsbClasses) if (found.Contains(c[0])) { kind = c[1]; break; }
    } catch { }
    usbKinds[container] = kind;
    return kind;
  }

  static void EmitUsb(bool force) {
    var devices = new Dictionary<string, Dictionary<string, object>>();
    foreach (var d in Await(DeviceInformation.FindAllAsync(UsbSelector, new[] { "System.Devices.ContainerId" }))) {
      string container = Prop(d, "System.Devices.ContainerId");
      if (container == null) continue;
      container = container.Trim('{', '}');
      if (container == RootContainer || devices.ContainsKey(container)) continue;
      devices[container] = new Dictionary<string, object> { { "id", container }, { "name", d.Name }, { "kind", UsbKind(container) } };
    }
    var drives = new List<Dictionary<string, object>>();
    string system = (Environment.GetEnvironmentVariable("SystemDrive") ?? "C:") + "\\";
    foreach (var drive in DriveInfo.GetDrives()) {
      try {
        if (!drive.IsReady || string.Equals(drive.Name, system, StringComparison.OrdinalIgnoreCase)) continue;
        if (drive.DriveType != DriveType.Removable && drive.DriveType != DriveType.Fixed) continue;
        drives.Add(new Dictionary<string, object> {
          { "letter", drive.Name.Substring(0, 2) }, { "label", drive.VolumeLabel }, { "size", drive.TotalSize },
          { "free", drive.AvailableFreeSpace }, { "removable", drive.DriveType == DriveType.Removable },
        });
      } catch { }
    }
    string key = string.Join(",", devices.Keys.OrderBy(k => k, StringComparer.Ordinal).Concat(drives.Select(d => (string)d["letter"]).OrderBy(k => k, StringComparer.Ordinal)));
    if (!force && key == lastUsb) return;
    lastUsb = key;
    var msg = Msg("usb");
    msg["devices"] = devices.Values.ToList();
    msg["drives"] = drives;
    Send(msg);
  }

  // Keluarkan drive dengan aman ("Eject" di File Explorer). Objek Shell butuh thread STA.
  static void EjectDrive(string letter) {
    if (!Regex.IsMatch(letter ?? "", "^[A-Za-z]:$")) return;
    var t = new Thread(() => {
      try {
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("Shell.Application"));
        dynamic item = shell.Namespace(17).ParseName(letter);
        if (item != null) item.InvokeVerb("Eject");
      } catch (Exception e) { Log("eject: " + e.Message); }
    });
    t.SetApartmentState(ApartmentState.STA);
    t.Start();
    t.Join(10000);
  }

  // ---------- Privasi: aplikasi yang sedang memakai mikrofon / kamera ----------
  const string ConsentRoot = @"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
  static string lastPrivacy;

  static List<string> CapabilityUsers(string cap) {
    var names = new SortedSet<string>(StringComparer.Ordinal);
    using (var baseKey = Registry.CurrentUser.OpenSubKey(ConsentRoot + "\\" + cap)) {
      if (baseKey == null) return names.ToList();
      var scan = new List<Tuple<RegistryKey, bool>> { Tuple.Create(baseKey, false) };
      var np = baseKey.OpenSubKey("NonPackaged");
      if (np != null) scan.Add(Tuple.Create(np, true));
      foreach (var pair in scan) {
        foreach (var sub in pair.Item1.GetSubKeyNames()) {
          if (sub == "NonPackaged") continue;
          using (var k = pair.Item1.OpenSubKey(sub)) {
            if (k == null) continue;
            object start = k.GetValue("LastUsedTimeStart"), stop = k.GetValue("LastUsedTimeStop");
            if (start == null || Convert.ToInt64(start) == 0 || Convert.ToInt64(stop ?? 0L) != 0) continue;
          }
          // "C:#Users#…#Zoom.exe" → "Zoom"; "MSTeams_8wekyb3d8bbwe" → "MSTeams"
          string name = pair.Item2 ? Path.GetFileNameWithoutExtension(sub.Split('#').Last()) : sub.Split('_')[0];
          if (Regex.IsMatch(name, "^(Zenopod|electron)$", RegexOptions.IgnoreCase)) continue;
          names.Add(name);
        }
      }
      if (np != null) np.Close();
    }
    return names.ToList();
  }

  static void EmitPrivacy(bool force) {
    List<string> mic = new List<string>(), camera = new List<string>();
    try { mic = CapabilityUsers("microphone"); camera = CapabilityUsers("webcam"); } catch { }
    string key = string.Join(",", mic) + "|" + string.Join(",", camera);
    if (!force && key == lastPrivacy) return;
    lastPrivacy = key;
    var msg = Msg("privacy");
    msg["mic"] = mic;
    msg["camera"] = camera;
    Send(msg);
  }

  // ---------- OCR (bawaan Windows, offline) ----------
  static void ReadText(string id, string file) {
    try {
      var engine = OcrEngine.TryCreateFromUserProfileLanguages();
      if (engine == null) {
        var lang = OcrEngine.AvailableRecognizerLanguages.FirstOrDefault();
        if (lang != null) engine = OcrEngine.TryCreateFromLanguage(lang);
      }
      if (engine == null) {
        var e = Msg("ocr");
        e["id"] = id;
        e["error"] = "no-language";
        Send(e);
        return;
      }
      var sf = Await(StorageFile.GetFileFromPathAsync(file));
      using (var stream = Await(sf.OpenAsync(FileAccessMode.Read))) {
        var decoder = Await(BitmapDecoder.CreateAsync(stream));
        var bitmap = Await(decoder.GetSoftwareBitmapAsync());
        var result = Await(engine.RecognizeAsync(bitmap));
        var msg = Msg("ocr");
        msg["id"] = id;
        msg["text"] = string.Join("\n", result.Lines.Select(l => l.Text));
        msg["lang"] = engine.RecognizerLanguage.LanguageTag;
        Send(msg);
      }
    } catch (Exception ex) {
      var e = Msg("ocr");
      e["id"] = id;
      e["error"] = ex.Message;
      Send(e);
    } finally {
      try { File.Delete(file); } catch { }
    }
  }

  // ---------- Suara Zeno (TTS) ----------
  static SpeechSynthesizer synth;

  static void EmitVoices() {
    var msg = Msg("voices");
    msg["voices"] = SpeechSynthesizer.AllVoices.Select(v => (object)new Dictionary<string, object> { { "id", v.Id }, { "name", v.DisplayName }, { "lang", v.Language } }).ToList();
    Send(msg);
  }

  static void Speak(string id, string payload) {
    if (synth == null) return;
    var json = Json.Deserialize<Dictionary<string, object>>(Encoding.UTF8.GetString(Convert.FromBase64String(payload)));
    object voiceId;
    if (json.TryGetValue("voice", out voiceId) && voiceId != null) {
      var voice = SpeechSynthesizer.AllVoices.FirstOrDefault(v => v.Id == voiceId.ToString());
      if (voice != null) synth.Voice = voice;
    }
    object rate, pitch, text;
    if (json.TryGetValue("rate", out rate) && rate != null) synth.Options.SpeakingRate = Convert.ToDouble(rate);
    if (json.TryGetValue("pitch", out pitch) && pitch != null) synth.Options.AudioPitch = Convert.ToDouble(pitch);
    json.TryGetValue("text", out text);
    using (var stream = Await(synth.SynthesizeTextToStreamAsync(Convert.ToString(text)))) {
      var msg = Msg("speech");
      msg["id"] = id;
      msg["data"] = "data:audio/wav;base64," + Convert.ToBase64String(ReadAll(stream));
      Send(msg);
    }
  }

  // ---------- Mengetik, Caps/Num Lock, jendela aktif ----------
  static uint lastInputTick;
  static string lastCursor = "";
  static int typingUntil;
  static bool typing;

  // Mengetik = ada input baru sementara kursor mouse diam. Tombol yang ditekan TIDAK dibaca.
  static void EmitTyping() {
    uint t = Win.LastInput();
    string c = Win.Cursor();
    int now = Environment.TickCount;
    if (lastInputTick != 0 && t != lastInputTick && c == lastCursor) typingUntil = now + 1400;
    lastInputTick = t;
    lastCursor = c;
    bool active = typingUntil - now > 0;
    if (active != typing) {
      typing = active;
      var msg = Msg("typing");
      msg["active"] = active;
      Send(msg);
    }
  }

  static string lastLocks;
  static void EmitLocks(bool force) {
    bool caps = Console.CapsLock, num = Console.NumberLock;
    string key = caps + "|" + num;
    if (!force && key == lastLocks) return;
    lastLocks = key;
    var msg = Msg("locks");
    msg["caps"] = caps;
    msg["num"] = num;
    Send(msg);
  }

  static readonly Dictionary<uint, string> appNames = new Dictionary<uint, string>();
  static string lastForeground;

  static void EmitForeground() {
    uint pid = Win.ForegroundPid();
    string name = null, processName = null;
    if (pid > 0) {
      Process proc = null;
      try { proc = Process.GetProcessById((int)pid); } catch { }
      if (proc != null) {
        processName = proc.ProcessName;
        if (processName == "ApplicationFrameHost") name = Win.ForegroundTitle(); // aplikasi Store: judul jendela
        else if (Regex.IsMatch(processName, "^(LockApp|Idle)$")) name = null;
        else {
          if (!appNames.TryGetValue(pid, out name)) {
            string desc = null;
            try { desc = proc.MainModule.FileVersionInfo.FileDescription; } catch { }
            if (string.IsNullOrWhiteSpace(desc) || desc.Length > 40) desc = processName;
            name = desc.Trim();
            if (appNames.Count > 300) appNames.Clear();
            appNames[pid] = name;
          }
        }
      }
    }
    string key = pid + "|" + name;
    if (key == lastForeground) return;
    lastForeground = key;
    var msg = Msg("foreground");
    msg["app"] = name;
    msg["process"] = processName;
    Send(msg);
  }

  // ---------- Internet & presentasi ----------
  static string lastPresenting;
  static void EmitNet() {
    long[] rate = Net.Rate();
    var msg = Msg("net");
    msg["down"] = rate[0];
    msg["up"] = rate[1];
    Send(msg);
  }

  static void EmitPresenting() {
    string reason = Present.Reason();
    if (reason == lastPresenting) return;
    lastPresenting = reason;
    var msg = Msg("presenting");
    msg["reason"] = reason == "" ? null : reason;
    Send(msg);
  }

  // ---------- Perintah ----------
  static void Run(string line) {
    string[] parts = line.Trim().Split(new[] { ' ', '\t' }, 2, StringSplitOptions.RemoveEmptyEntries);
    if (parts.Length == 0) return;
    string cmd = parts[0], rest = parts.Length > 1 ? parts[1] : "";
    string[] p = rest.Split(new[] { ' ', '\t' }, 2, StringSplitOptions.RemoveEmptyEntries);
    string a = p.Length > 0 ? p[0] : "", b = p.Length > 1 ? p[1] : "";
    switch (cmd) {
      case "toggle": case "next": case "prev": case "seek": MediaCommand(cmd, rest.Trim()); break;
      case "refresh": EmitMedia(true); EmitNotifications(true); break;
      case "dismiss": if (listener != null) listener.RemoveNotification(uint.Parse(rest.Trim())); break;
      case "clear": ClearNotifications(); break;
      case "eject": EjectDrive(rest.Trim()); break;
      case "wallpaper": Win.SetWallpaper(rest.Trim()); break;
      case "voices": EmitVoices(); break;
      case "speak": Speak(a, b); break;
      case "ocr": ReadText(a, b); break;
      case "quick": SetQuick(a, b); Thread.Sleep(250); EmitQuick(true); break;
      case "meet": {
        var m = Msg("meet");
        m["action"] = b;
        m["result"] = Meet.Run(a, b);
        Send(m);
        Thread.Sleep(600);
        EmitPrivacy(true);
        break;
      }
    }
  }

  static void Try(Action action) {
    try { action(); } catch (Exception e) { Log(e.GetType().Name + ": " + e.Message); }
  }

  [MTAThread]
  static void Main() {
    stdout = Console.OpenStandardOutput();
    manager = Await(GlobalSystemMediaTransportControlsSessionManager.RequestAsync());
    Try(InitNotifications);
    Try(() => radioAccess = Await(Radio.RequestAccessAsync()) == RadioAccessStatus.Allowed);
    Try(() => synth = new SpeechSynthesizer());
    Try(WatchBrightness);

    // Baris perintah dibaca di thread sendiri; loop utama menunggu ≤300 ms seperti bridge.ps1.
    var commands = new BlockingCollection<string>();
    var input = new Thread(() => {
      var reader = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
      string line;
      while ((line = reader.ReadLine()) != null) commands.Add(line);
      commands.CompleteAdding(); // stdin ditutup = Zenopod keluar
    });
    input.IsBackground = true;
    input.Start();

    Try(() => EmitMedia(true));
    Try(() => EmitNotifications(true));
    Try(EmitVoices);
    Try(() => EmitQuick(true));
    Try(() => EmitBluetooth(true));
    Try(() => EmitUsb(true));
    Try(() => EmitPrivacy(true));
    Try(() => EmitLocks(true));

    int fastTick = 0, quickTick = 0;
    while (true) {
      string line;
      bool got;
      try { got = commands.TryTake(out line, 300); } catch (InvalidOperationException) { break; }
      if (got) {
        Try(() => Run(line));
        Thread.Sleep(150);
      } else if (commands.IsCompleted) break;
      Try(EmitTyping);
      Try(() => EmitLocks(false));
      Try(CheckVolume);
      if (brightnessChanged) {
        brightnessChanged = false;
        Try(() => EmitQuick(false));
      }
      // Sisanya tiap ±0,9 dtk.
      if (++fastTick < 3) continue;
      fastTick = 0;
      Try(() => EmitMedia(false));
      Try(() => EmitNotifications(false));
      quickTick++;
      Try(EmitForeground);
      Try(EmitNet);
      if (quickTick % 2 == 0) {
        Try(() => EmitUsb(false));
        Try(() => EmitPrivacy(false));
        Try(EmitPresenting);
      }
      if (quickTick >= 6) {
        quickTick = 0;
        Try(() => EmitQuick(false));
        Try(() => EmitBluetooth(false));
      }
    }
    if (brightnessWatcher != null) Try(brightnessWatcher.Stop);
  }
}

// ---------- Volume speaker & mikrofon (Core Audio) ----------
[Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioEndpointVolume {
  int f(); int g(); int h(); int i();
  int SetMasterVolumeLevelScalar(float fLevel, Guid pguidEventContext);
  int j();
  int GetMasterVolumeLevelScalar(out float pfLevel);
  int k(); int l(); int m(); int n();
  int SetMute([MarshalAs(UnmanagedType.Bool)] bool bMute, Guid pguidEventContext);
  int GetMute(out bool pbMute);
}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice { int Activate(ref Guid id, int clsCtx, int activationParams, out IAudioEndpointVolume aev); }
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator { int f(); int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice endpoint); }
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumeratorComObject { }

static class Audio {
  // flow 0 = speaker, 1 = mikrofon; role 0 = konsol, 1 = multimedia, 2 = komunikasi (rapat).
  static IAudioEndpointVolume Endpoint(int flow, int role) {
    var enumerator = new MMDeviceEnumeratorComObject() as IMMDeviceEnumerator;
    IMMDevice dev;
    Marshal.ThrowExceptionForHR(enumerator.GetDefaultAudioEndpoint(flow, role, out dev));
    IAudioEndpointVolume epv;
    var id = typeof(IAudioEndpointVolume).GUID;
    Marshal.ThrowExceptionForHR(dev.Activate(ref id, 23, 0, out epv));
    return epv;
  }
  static IAudioEndpointVolume Vol() { return Endpoint(0, 1); }
  public static bool MicMute {
    get { bool m; Marshal.ThrowExceptionForHR(Endpoint(1, 2).GetMute(out m)); return m; }
    set {
      Marshal.ThrowExceptionForHR(Endpoint(1, 2).SetMute(value, Guid.Empty));
      try { Marshal.ThrowExceptionForHR(Endpoint(1, 0).SetMute(value, Guid.Empty)); } catch { }
    }
  }
  public static float Volume {
    get { float v; Marshal.ThrowExceptionForHR(Vol().GetMasterVolumeLevelScalar(out v)); return v; }
    set { Marshal.ThrowExceptionForHR(Vol().SetMasterVolumeLevelScalar(value, Guid.Empty)); }
  }
  public static bool Mute {
    get { bool m; Marshal.ThrowExceptionForHR(Vol().GetMute(out m)); return m; }
    set { Marshal.ThrowExceptionForHR(Vol().SetMute(value, Guid.Empty)); }
  }
}

// ---------- Jendela aktif, input, wallpaper ----------
static class Win {
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int max);
  [StructLayout(LayoutKind.Sequential)] struct LastInputInfo { public uint cbSize; public uint dwTime; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LastInputInfo info);
  [StructLayout(LayoutKind.Sequential)] struct Point { public int X; public int Y; }
  [DllImport("user32.dll")] static extern bool GetCursorPos(out Point p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool SystemParametersInfo(uint action, uint param, string value, uint flags);

  public static uint ForegroundPid() { uint pid; GetWindowThreadProcessId(GetForegroundWindow(), out pid); return pid; }
  public static string ForegroundTitle() { var sb = new StringBuilder(256); GetWindowText(GetForegroundWindow(), sb, 256); return sb.ToString(); }
  public static uint LastInput() { var i = new LastInputInfo(); i.cbSize = (uint)Marshal.SizeOf(i); GetLastInputInfo(ref i); return i.dwTime; }
  public static string Cursor() { Point p; GetCursorPos(out p); return p.X + "," + p.Y; }
  // SPI_SETDESKWALLPAPER, simpan ke profil + kabari aplikasi lain
  public static bool SetWallpaper(string file) { return SystemParametersInfo(0x0014, 0, file, 0x01 | 0x02); }
}

// ---------- Kecepatan internet ----------
static class Net {
  static long lastDown = -1, lastUp = -1;
  static readonly Stopwatch clock = Stopwatch.StartNew();
  // Byte/detik sejak panggilan sebelumnya, dijumlah dari adaptor aktif (tanpa loopback & adaptor virtual).
  public static long[] Rate() {
    long down = 0, up = 0;
    foreach (var nic in NetworkInterface.GetAllNetworkInterfaces()) {
      if (nic.OperationalStatus != OperationalStatus.Up) continue;
      if (nic.NetworkInterfaceType == NetworkInterfaceType.Loopback || nic.NetworkInterfaceType == NetworkInterfaceType.Tunnel) continue;
      if (Regex.IsMatch(nic.Description + " " + nic.Name, "virtual|hyper-v|vethernet|vmware|virtualbox|pseudo|loopback|wsl", RegexOptions.IgnoreCase)) continue;
      try {
        var s = nic.GetIPStatistics();
        down += s.BytesReceived;
        up += s.BytesSent;
      } catch { }
    }
    double seconds = clock.Elapsed.TotalSeconds;
    clock.Restart();
    var rate = new long[] { 0, 0 };
    if (lastDown >= 0 && seconds > 0.2) {
      rate[0] = (long)Math.Max(0, (down - lastDown) / seconds);
      rate[1] = (long)Math.Max(0, (up - lastUp) / seconds);
    }
    lastDown = down;
    lastUp = up;
    return rate;
  }
}

// ---------- Mode presentasi: berbagi layar / slideshow ----------
static class Present {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  static readonly Dictionary<uint, string> names = new Dictionary<uint, string>();
  static readonly Regex sharing = new Regex(
    "is sharing (your screen|a window|this tab|your entire screen)|sedang membagikan|membagikan layar|berbagi layar|" +
    "sharing control bar|bilah kontrol berbagi|you are screen sharing|you're sharing|anda sedang berbagi|stop sharing|hentikan berbagi",
    RegexOptions.IgnoreCase);

  static string App(uint pid) {
    string name;
    if (names.TryGetValue(pid, out name)) return name;
    try { name = Process.GetProcessById((int)pid).ProcessName.ToLowerInvariant(); } catch { name = ""; }
    if (names.Count > 400) names.Clear();
    names[pid] = name;
    return name;
  }

  static string Label(string app, string title) {
    if (title.Contains("meet.google")) return "Google Meet";
    if (title.Contains("teams.")) return "Teams";
    if (app.StartsWith("zoom")) return "Zoom";
    if (app.Contains("teams")) return "Teams";
    if (app.Contains("webex") || app.StartsWith("ciscocollab")) return "Webex";
    if (app == "powerpnt") return "PowerPoint";
    if (app == "chrome") return "Chrome";
    if (app == "msedge") return "Edge";
    if (app == "firefox" || app == "brave" || app == "opera") return "Browser";
    if (app == "slack") return "Slack";
    if (app == "discord") return "Discord";
    return "Berbagi layar";
  }

  // Alasan presentasi ("Zoom", "PowerPoint", …) atau "" bila tidak sedang presentasi.
  public static string Reason() {
    string found = "";
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      var cls = new StringBuilder(128);
      GetClassName(h, cls, 128);
      string c = cls.ToString();
      if (c == "screenClass") { found = "PowerPoint"; return false; }
      if (c == "ZPFloatToolbarClass") { found = "Zoom"; return false; }
      var title = new StringBuilder(256);
      if (GetWindowText(h, title, 256) == 0) return true;
      string text = title.ToString();
      if (!sharing.IsMatch(text)) return true;
      uint pid;
      GetWindowThreadProcessId(h, out pid);
      found = Label(App(pid), text.ToLowerInvariant());
      return false;
    }, IntPtr.Zero);
    return found;
  }
}

// ---------- Kontrol rapat: kamera / mikrofon lewat pintasan aplikasi rapat ----------
static class Meet {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool attach);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);

  static readonly string[] Browsers = { "chrome", "msedge", "firefox", "brave", "opera" };
  static readonly Regex MeetTitle = new Regex(@"^Meet\s*[-–]|Google Meet|meet\.google\.com", RegexOptions.IgnoreCase);
  // Jendela rapat Zoom ("Zoom Meeting" / "Rapat Zoom"), bukan jendela utama Zoom Workplace.
  static readonly Regex ZoomMeeting = new Regex(@"zoom meeting|rapat zoom|zoom webinar", RegexOptions.IgnoreCase);

  static string ProcessName(IntPtr h) {
    uint pid;
    GetWindowThreadProcessId(h, out pid);
    try { return Process.GetProcessById((int)pid).ProcessName.ToLowerInvariant(); } catch { return ""; }
  }

  // Tab Meet di browser; jendela rapat Zoom; selain itu jendela terbesar milik aplikasi rapat itu.
  static IntPtr Find(string app) {
    bool browser = Array.IndexOf(Browsers, app) >= 0;
    IntPtr best = IntPtr.Zero;
    long bestArea = 0;
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      var title = new StringBuilder(256);
      if (GetWindowText(h, title, 256) == 0) return true;
      string name = ProcessName(h);
      string text = title.ToString();
      if (browser) {
        if (Array.IndexOf(Browsers, name) >= 0 && MeetTitle.IsMatch(text)) { best = h; return false; }
        return true;
      }
      if (app == "zoom") {
        if (name == "zoom" && ZoomMeeting.IsMatch(text)) { best = h; return false; }
        return true;
      }
      if (!(name == app || (app.Contains("teams") && name.Contains("teams")))) return true;
      RECT r;
      GetWindowRect(h, out r);
      long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
      if (area > bestArea) { bestArea = area; best = h; }
      return true;
    }, IntPtr.Zero);
    return best;
  }

  // Pintasan bawaan tiap aplikasi rapat (Ctrl 0x11, Shift 0x10, Alt 0x12).
  static byte[] Keys(string app, string action) {
    bool cam = action == "camera";
    if (app == "zoom") return cam ? new byte[] { 0x12, 0x56 } : new byte[] { 0x12, 0x41 };
    if (app.Contains("teams")) return cam ? new byte[] { 0x11, 0x10, 0x4F } : new byte[] { 0x11, 0x10, 0x4D };
    if (app == "webex" || app == "ciscocollabhost") return cam ? new byte[] { 0x11, 0x10, 0x56 } : new byte[] { 0x11, 0x4D };
    if (app == "skype") return cam ? new byte[] { 0x11, 0x10, 0x4B } : new byte[] { 0x11, 0x4D };
    if (Array.IndexOf(Browsers, app) >= 0) return cam ? new byte[] { 0x11, 0x45 } : new byte[] { 0x11, 0x44 };
    return null;
  }

  static void Focus(IntPtr h) {
    if (IsIconic(h)) ShowWindow(h, 9);
    IntPtr fg = GetForegroundWindow();
    uint ignore;
    uint fgThread = GetWindowThreadProcessId(fg, out ignore);
    uint me = GetCurrentThreadId();
    AttachThreadInput(me, fgThread, true);
    BringWindowToTop(h);
    SetForegroundWindow(h);
    AttachThreadInput(me, fgThread, false);
  }

  // action: "camera" | "mic" | "show". Hasil: ok | none (jendela tidak ketemu) | unsupported.
  public static string Run(string app, string action) {
    app = (app ?? "").ToLowerInvariant();
    IntPtr h = Find(app);
    if (h == IntPtr.Zero) return "none";
    if (action == "show") { Focus(h); return "ok"; }
    byte[] keys = Keys(app, action);
    if (keys == null) return "unsupported";
    IntPtr previous = GetForegroundWindow();
    Focus(h);
    Thread.Sleep(150);
    foreach (byte k in keys) keybd_event(k, 0, 0, UIntPtr.Zero);
    for (int i = keys.Length - 1; i >= 0; i--) keybd_event(keys[i], 0, 2, UIntPtr.Zero);
    Thread.Sleep(120);
    if (previous != IntPtr.Zero && previous != h) Focus(previous);
    return "ok";
  }
}
