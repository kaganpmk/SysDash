using System.Windows;
using SysDash.Services;
using MediaBrush = System.Windows.Media.Brush;

namespace SysDash;

/// <summary>
/// "iPad'e bağla" penceresi: 6 haneli kodu, durum satirini ve roleyi gosterir.
/// Baglanti kurulunca ana panel gizlenir; pencere kapaninca panel geri gelir.
/// </summary>
public partial class RemoteWindow : Window
{
    private readonly RemoteService _service;
    private readonly Action<bool> _setPanelHidden;
    private bool _panelHidden;
    private bool _closed;

    public RemoteWindow(RemoteService service, Action<bool> setPanelHidden)
    {
        _service = service;
        _setPanelHidden = setPanelHidden;
        InitializeComponent();

        CodeText.Text = service.Code.Length == 6
            ? $"{service.Code[..3]} {service.Code[3..]}"
            : service.Code;
        AddressText.Text = service.RelayHost;

        _service.StatusChanged += OnStatusChanged;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        _service.Start();
    }

    private void OnStatusChanged(RemoteStatus status, string message)
    {
        // Olay arka plan is parcacigindan gelir; UI'a Dispatcher ile tasinir.
        Dispatcher.BeginInvoke(new Action(() =>
        {
            if (_closed) return;
            StatusText.Text = message;
            ApplyStatusVisual(status);
            SetPanelHidden(status == RemoteStatus.Connected);
        }));
    }

    private void ApplyStatusVisual(RemoteStatus status)
    {
        var dotKey = status switch
        {
            RemoteStatus.Connected => "AccentBrush",
            RemoteStatus.Reconnecting => "UpBrush",
            _ => "MutedBrush"
        };
        StatusDot.Fill = (MediaBrush)FindResource(dotKey);
        StatusText.Foreground = (MediaBrush)FindResource(
            status == RemoteStatus.Connected ? "TextBrush" : "MutedBrush");
    }

    private void SetPanelHidden(bool hidden)
    {
        if (_panelHidden == hidden) return;
        _panelHidden = hidden;
        _setPanelHidden(hidden);
    }

    private void OnDisconnectClick(object sender, RoutedEventArgs e)
    {
        _service.Stop();
        Close();
    }

    private void OnClosing(object? sender, System.ComponentModel.CancelEventArgs e)
    {
        _service.Stop();
    }

    private void OnClosed(object? sender, EventArgs e)
    {
        _closed = true;
        _service.StatusChanged -= OnStatusChanged;
        SetPanelHidden(false);
    }
}
