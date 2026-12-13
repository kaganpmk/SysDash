using System.Globalization;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;

namespace SysDash.Services;

/// <summary>Uzak gorunum karesindeki tek diskin ham degerleri.</summary>
public sealed record RemoteDisk(string Name, float UsedGb, float TotalGb, float Percent);

/// <summary>
/// DashboardViewModel'in o anki degerlerinden uretilen kare anlik goruntusu.
/// RemoteService bunu olcum yapmadan okur; tek ornekleyici VM'dir.
/// </summary>
public sealed record RemoteSnapshot(
    float CpuPct, float? CpuTemp, string? CpuName,
    float GpuPct, float? GpuTemp, float? VramUsedGb, float? VramTotalGb, string? GpuName,
    float RamUsedGb, float RamTotalGb, float RamPct,
    float DownMbps, float UpMbps, int? PingMs, string? Iface,
    IReadOnlyList<RemoteDisk> Disks, long UptimeSec);

public enum RemoteStatus
{
    Idle,
    Connecting,
    WaitingForViewer,
    Connected,
    Reconnecting,
    Stopped
}

/// <summary>
/// iPad uzak gorunum host'u: role'ye (Cloudflare Worker + Durable Object) baglanir,
/// saniyede bir kare gonderir. Sozlesme: remote/PROTOCOL.md.
/// Yeni NuGet paketi yok: ClientWebSocket + System.Text.Json.
/// </summary>
public sealed class RemoteService
{
    public const string DefaultUrl = "wss://sysdash.alperpamuk.me/ws";

    /// <summary>PROTOCOL.md §3: kare 2 KB'i gecmemeli.</summary>
    private const int MaxFrameBytes = 2048;

    /// <summary>PROTOCOL.md §4: 1, 2, 4, 8, 15, 15... sn ussel geri cekilme.</summary>
    private static readonly int[] BackoffSeconds = { 1, 2, 4, 8, 15 };

    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        // Turkce disk etiketleri \uXXXX olarak kacislanip kareyi buyutmesin.
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping
    };

    private readonly Func<RemoteSnapshot> _snapshotProvider;
    private readonly string _baseUrl;
    private readonly CancellationTokenSource _cts = new();
    private readonly object _gate = new();
    private ClientWebSocket? _socket;
    private Task? _loop;
    private bool _stopped;

    /// <summary>6 haneli oda kodu. Baglanti kopsa da degismez (host ayni koda doner).</summary>
    public string Code { get; }

    /// <summary>Ipucu satirinda gosterilen role adresi (ornek: sysdash.alperpamuk.me).</summary>
    public string RelayHost { get; }

    public RemoteStatus Status { get; private set; } = RemoteStatus.Idle;

    /// <summary>Durum degisimi. Arka plan is parcacigindan gelir; UI tarafi Dispatcher'a tasimali.</summary>
    public event Action<RemoteStatus, string>? StatusChanged;

    public RemoteService(Func<RemoteSnapshot> snapshotProvider, string? remoteUrl = null)
    {
        _snapshotProvider = snapshotProvider;
        Code = RandomNumberGenerator.GetInt32(100000, 1000000).ToString(CultureInfo.InvariantCulture);

        var url = string.IsNullOrWhiteSpace(remoteUrl) ? new ConfigService().Load().RemoteUrl : remoteUrl;
        _baseUrl = string.IsNullOrWhiteSpace(url) ? DefaultUrl : url.Trim();
        RelayHost = Uri.TryCreate(_baseUrl, UriKind.Absolute, out var parsed) ? parsed.Host : _baseUrl;

        Log.Info($"Uzak gorunum hazir: kod {Code}, role {_baseUrl}");
    }

    public void Start()
    {
        lock (_gate)
        {
            if (_loop != null || _stopped) return;
            _loop = Task.Run(() => RunAsync(_cts.Token));
        }
    }

    public void Stop()
    {
        lock (_gate)
        {
            if (_stopped) return;
            _stopped = true;
        }

        try
        {
            _cts.Cancel();
        }
        catch (ObjectDisposedException ex)
        {
            Log.Warn("Uzak gorunum iptal kaynagi zaten kapali.", ex);
        }

        ClientWebSocket? socket;
        lock (_gate) socket = _socket;
        _ = CloseQuietlyAsync(socket);
        Log.Info("Uzak gorunum durduruldu.");
    }

    // ------------------------------------------------------------------ kare

    /// <summary>
    /// PROTOCOL.md §3 karesini uretir. Saf fonksiyon: test edilebilir, soket gerektirmez.
    /// pct 0-100, hizlar Mbit/s, disks[].pct bilinmiyorsa -1.
    /// </summary>
    public static string BuildFrameJson(RemoteSnapshot s)
    {
        var frame = new FrameDto
        {
            V = 1,
            Ts = DateTimeOffset.UtcNow.ToUnixTimeSeconds(),
            Host = Environment.MachineName,
            Cpu = new CpuDto
            {
                Pct = Pct(s.CpuPct),
                Temp = Round1(s.CpuTemp),
                Name = s.CpuName
            },
            Gpu = new GpuDto
            {
                Pct = Pct(s.GpuPct),
                Temp = Round1(s.GpuTemp),
                VramUsed = Round1(s.VramUsedGb),
                VramTotal = Round1(s.VramTotalGb),
                Name = s.GpuName
            },
            Ram = new RamDto
            {
                Used = Round1(s.RamUsedGb),
                Total = Round1(s.RamTotalGb),
                Pct = Pct(s.RamPct)
            },
            Net = new NetDto
            {
                DownMbps = Round1(s.DownMbps),
                UpMbps = Round1(s.UpMbps),
                PingMs = s.PingMs,
                Iface = s.Iface
            },
            Disks = s.Disks
                .Take(4)
                .Select(d => new DiskDto
                {
                    Name = d.Name,
                    UsedGb = Round1(d.UsedGb),
                    TotalGb = Round1(d.TotalGb),
                    Pct = DiskPct(d.Percent)
                })
                .ToList(),
            UptimeSec = s.UptimeSec
        };

        return JsonSerializer.Serialize(frame, JsonOptions);
    }

    private static float Pct(float value)
    {
        if (float.IsNaN(value)) return 0;
        return (float)Math.Round(Math.Clamp(value, 0f, 100f), 1);
    }

    private static float Round1(float value) => (float)Math.Round(value, 1);

    private static float? Round1(float? value) =>
        value.HasValue && !float.IsNaN(value.Value) ? (float)Math.Round(value.Value, 1) : null;

    private static int DiskPct(float percent)
    {
        if (float.IsNaN(percent) || percent < 0) return -1;
        return (int)Math.Round(Math.Clamp(percent, 0f, 100f));
    }

    // ------------------------------------------------------------- baglanti

    private async Task RunAsync(CancellationToken ct)
    {
        var attempt = 0;

        while (!ct.IsCancellationRequested)
        {
            var connected = false;
            try
            {
                connected = await ConnectAndPumpAsync(ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                break;
            }
            catch (Exception ex)
            {
                Log.Warn("Uzak gorunum baglantisi beklenmedik sekilde bitti.", ex);
            }

            if (ct.IsCancellationRequested) break;

            // Baglanti kurulduysa geri cekilme sifirlanir: 1, 2, 4, 8, 15, 15...
            if (connected) attempt = 0;

            var delay = BackoffSeconds[Math.Min(attempt, BackoffSeconds.Length - 1)];
            attempt++;
            SetStatus(RemoteStatus.Reconnecting, $"Bağlantı koptu, yeniden deneniyor ({delay} sn)");

            try
            {
                await Task.Delay(TimeSpan.FromSeconds(delay), ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                break;
            }
        }

        SetStatus(RemoteStatus.Stopped, "Bağlantı kesildi");
    }

    /// <summary>Tek oturum: baglan, kare gonder, role mesajlarini dinle. Baglanti kurulduysa true.</summary>
    private async Task<bool> ConnectAndPumpAsync(CancellationToken ct)
    {
        var uri = new Uri($"{_baseUrl}?role=host&code={Code}");
        using var socket = new ClientWebSocket();
        socket.Options.KeepAliveInterval = TimeSpan.FromSeconds(20);

        SetStatus(RemoteStatus.Connecting, "Bağlanıyor…");
        try
        {
            await socket.ConnectAsync(uri, ct).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch (Exception ex)
        {
            // Role henuz deploy edilmediyse buraya duser: cokme yok, log + geri cekilme var.
            Log.Warn($"Role baglanilamadi ({uri.Host}): role yok / baglanilamadi.", ex);
            return false;
        }

        lock (_gate) _socket = socket;
        Log.Info($"Role baglandi: {uri.Host}, kod {Code}");
        SetStatus(RemoteStatus.WaitingForViewer, "Röle bağlı, iPad bekleniyor…");

        using var linked = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var send = SendLoopAsync(socket, linked.Token);
        var receive = ReceiveLoopAsync(socket, linked.Token);

        try
        {
            await Task.WhenAny(send, receive).ConfigureAwait(false);
        }
        finally
        {
            linked.Cancel();
            await ObserveAsync(send, "Kare gonderimi").ConfigureAwait(false);
            await ObserveAsync(receive, "Role mesajlari").ConfigureAwait(false);
            lock (_gate) _socket = null;
        }

        return true;
    }

    private async Task SendLoopAsync(ClientWebSocket socket, CancellationToken ct)
    {
        var next = DateTime.UtcNow;

        while (!ct.IsCancellationRequested && socket.State == WebSocketState.Open)
        {
            try
            {
                var json = BuildFrameJson(_snapshotProvider());
                var bytes = Encoding.UTF8.GetBytes(json);
                if (bytes.Length > MaxFrameBytes)
                    Log.Warn($"Kare boyutu {bytes.Length} bayt; sozlesme siniri {MaxFrameBytes} bayt asildi.");

                await socket.SendAsync(bytes.AsMemory(), WebSocketMessageType.Text, true, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                throw;
            }
            catch (Exception ex)
            {
                // Kare uretimi/sendi patlarsa oturum duser; disaridaki dongu yeniden baglanir.
                Log.Warn("Kare gonderilemedi.", ex);
                throw;
            }

            next = next.AddSeconds(1);
            var wait = next - DateTime.UtcNow;
            if (wait < TimeSpan.Zero) wait = TimeSpan.Zero;
            await Task.Delay(wait, ct).ConfigureAwait(false);
        }
    }

    private async Task ReceiveLoopAsync(ClientWebSocket socket, CancellationToken ct)
    {
        var buffer = new byte[4096];
        var text = new StringBuilder();

        while (!ct.IsCancellationRequested && socket.State == WebSocketState.Open)
        {
            var result = await socket.ReceiveAsync(buffer.AsMemory(), ct).ConfigureAwait(false);

            if (result.MessageType == WebSocketMessageType.Close)
            {
                var code = (int)(socket.CloseStatus ?? WebSocketCloseStatus.Empty);
                var reason = socket.CloseStatusDescription ?? "";
                Log.Info($"Role kapatti: {code} {reason}".TrimEnd());

                if (code == 4409)
                {
                    // Ayni kodla baska bir host baglandi; yeniden baglanmak onu tekrar dusurur.
                    Log.Error("Kod cakismasi (4409): ayni kodla baska bir host baglandi, yeniden denenmiyor.");
                    SetStatus(RemoteStatus.Stopped, "Kod çakışması, bağlantı kapatıldı");
                    _cts.Cancel();
                }
                return;
            }

            text.Append(Encoding.UTF8.GetString(buffer, 0, result.Count));
            if (!result.EndOfMessage) continue;

            var message = text.ToString();
            text.Clear();
            HandleRelayMessage(message);
        }
    }

    private void HandleRelayMessage(string message)
    {
        try
        {
            using var doc = JsonDocument.Parse(message);
            if (!doc.RootElement.TryGetProperty("type", out var typeElement) ||
                typeElement.ValueKind != JsonValueKind.String)
            {
                Log.Warn($"Role mesaji 'type' icermiyor: {Truncate(message)}");
                return;
            }

            switch (typeElement.GetString())
            {
                case "viewer_joined":
                    Log.Info("iPad baglandi.");
                    SetStatus(RemoteStatus.Connected, "iPad bağlı");
                    break;

                case "viewer_left":
                    Log.Info("iPad ayrildi.");
                    SetStatus(RemoteStatus.WaitingForViewer, "iPad ayrıldı, bekleniyor…");
                    break;

                case "paired":
                case "waiting":
                case "host_gone":
                    // Host tarafinda beklenmeyen ama sozlesmede tanimli mesajlar: yalniz logla.
                    Log.Info($"Role mesaji: {typeElement.GetString()}");
                    break;

                default:
                    Log.Warn($"Bilinmeyen role mesaji: {Truncate(message)}");
                    break;
            }
        }
        catch (JsonException ex)
        {
            Log.Warn($"Role mesaji cozulemedi: {Truncate(message)}", ex);
        }
    }

    private void SetStatus(RemoteStatus status, string message)
    {
        Status = status;
        try
        {
            StatusChanged?.Invoke(status, message);
        }
        catch (Exception ex)
        {
            Log.Warn("Uzak gorunum durum isleyicisi hata verdi.", ex);
        }
    }

    private static async Task ObserveAsync(Task task, string label)
    {
        try
        {
            await task.ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            // Beklenen kapanis.
        }
        catch (Exception ex)
        {
            Log.Warn($"{label} durdu.", ex);
        }
    }

    private static async Task CloseQuietlyAsync(ClientWebSocket? socket)
    {
        if (socket == null) return;
        try
        {
            if (socket.State == WebSocketState.Open)
            {
                await socket.CloseAsync(WebSocketCloseStatus.NormalClosure, "host stopped", CancellationToken.None)
                    .WaitAsync(TimeSpan.FromSeconds(2)).ConfigureAwait(false);
            }
        }
        catch (Exception ex)
        {
            Log.Warn("Soket duzgun kapatilamadi, iptal ediliyor.", ex);
            try
            {
                socket.Abort();
            }
            catch (Exception abortEx)
            {
                Log.Warn("Soket iptal edilemedi.", abortEx);
            }
        }
    }

    private static string Truncate(string value) =>
        value.Length <= 120 ? value : value[..120] + "…";

    // ------------------------------------------------------------ JSON DTO

    private sealed class FrameDto
    {
        public int V { get; set; }
        public long Ts { get; set; }
        public string Host { get; set; } = "";
        public CpuDto Cpu { get; set; } = new();
        public GpuDto Gpu { get; set; } = new();
        public RamDto Ram { get; set; } = new();
        public NetDto Net { get; set; } = new();
        public List<DiskDto> Disks { get; set; } = new();
        public long UptimeSec { get; set; }
    }

    private sealed class CpuDto
    {
        public float Pct { get; set; }
        public float? Temp { get; set; }
        public string? Name { get; set; }
    }

    private sealed class GpuDto
    {
        public float Pct { get; set; }
        public float? Temp { get; set; }
        public float? VramUsed { get; set; }
        public float? VramTotal { get; set; }
        public string? Name { get; set; }
    }

    private sealed class RamDto
    {
        public float Used { get; set; }
        public float Total { get; set; }
        public float Pct { get; set; }
    }

    private sealed class NetDto
    {
        public float DownMbps { get; set; }
        public float UpMbps { get; set; }
        public int? PingMs { get; set; }
        public string? Iface { get; set; }
    }

    private sealed class DiskDto
    {
        public string Name { get; set; } = "";
        public float UsedGb { get; set; }
        public float TotalGb { get; set; }
        public int Pct { get; set; }
    }
}
