using System.Windows;
using System.Windows.Media;
using Color = System.Windows.Media.Color;
using Point = System.Windows.Point;
using Pen = System.Windows.Media.Pen;
using Size = System.Windows.Size;

namespace SysDash.Controls;

public class GaugeControl : FrameworkElement
{
    public static readonly DependencyProperty PercentageProperty =
        DependencyProperty.Register(nameof(Percentage), typeof(double), typeof(GaugeControl),
            new FrameworkPropertyMetadata(0.0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty GaugeColorProperty =
        DependencyProperty.Register(nameof(GaugeColor), typeof(Color), typeof(GaugeControl),
            new FrameworkPropertyMetadata(Color.FromRgb(0x5C, 0x8A, 0x69), FrameworkPropertyMetadataOptions.AffectsRender, OnGaugeColorChanged));

    public static readonly DependencyProperty TrackColorProperty =
        DependencyProperty.Register(nameof(TrackColor), typeof(Color), typeof(GaugeControl),
            new FrameworkPropertyMetadata(Color.FromRgb(0x35, 0x39, 0x40), FrameworkPropertyMetadataOptions.AffectsRender, OnTrackColorChanged));

    public static readonly DependencyProperty StrokeThicknessProperty =
        DependencyProperty.Register(nameof(StrokeThickness), typeof(double), typeof(GaugeControl),
            new FrameworkPropertyMetadata(14.0, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty LabelProperty =
        DependencyProperty.Register(nameof(Label), typeof(string), typeof(GaugeControl),
            new FrameworkPropertyMetadata("", FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SubLabelProperty =
        DependencyProperty.Register(nameof(SubLabel), typeof(string), typeof(GaugeControl),
            new FrameworkPropertyMetadata("", FrameworkPropertyMetadataOptions.AffectsRender));

    private static Pen? _cachedGaugePen;
    private static Color _cachedGaugeColor;
    private static double _cachedGaugeThickness;
    private static Pen? _cachedTrackPen;
    private static Color _cachedTrackColor;
    private static double _cachedTrackThickness;

    private static void OnGaugeColorChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        _cachedGaugePen = null;
    }

    private static void OnTrackColorChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        _cachedTrackPen = null;
    }

    public double Percentage
    {
        get => (double)GetValue(PercentageProperty);
        set => SetValue(PercentageProperty, value);
    }

    public Color GaugeColor
    {
        get => (Color)GetValue(GaugeColorProperty);
        set => SetValue(GaugeColorProperty, value);
    }

    public Color TrackColor
    {
        get => (Color)GetValue(TrackColorProperty);
        set => SetValue(TrackColorProperty, value);
    }

    public double StrokeThickness
    {
        get => (double)GetValue(StrokeThicknessProperty);
        set => SetValue(StrokeThicknessProperty, value);
    }

    public string Label
    {
        get => (string)GetValue(LabelProperty);
        set => SetValue(LabelProperty, value);
    }

    public string SubLabel
    {
        get => (string)GetValue(SubLabelProperty);
        set => SetValue(SubLabelProperty, value);
    }

    private readonly Typeface _typeface = new("Consolas");

    protected override void OnRender(DrawingContext dc)
    {
        base.OnRender(dc);

        var w = ActualWidth;
        var h = ActualHeight;
        var size = Math.Min(w, h);
        if (size <= 0) return;

        var cx = w / 2;
        var cy = h / 2;
        var radius = (size - StrokeThickness) / 2 - 2;
        var startAngle = 135.0;
        var sweepAngle = 270.0;

        if (_cachedTrackPen == null || _cachedTrackColor != TrackColor || _cachedTrackThickness != StrokeThickness)
        {
            _cachedTrackPen = new Pen(new SolidColorBrush(TrackColor), StrokeThickness)
            { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
            _cachedTrackPen.Freeze();
            _cachedTrackColor = TrackColor;
            _cachedTrackThickness = StrokeThickness;
        }

        if (_cachedGaugePen == null || _cachedGaugeColor != GaugeColor || _cachedGaugeThickness != StrokeThickness)
        {
            _cachedGaugePen = new Pen(new SolidColorBrush(GaugeColor), StrokeThickness)
            { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
            _cachedGaugePen.Freeze();
            _cachedGaugeColor = GaugeColor;
            _cachedGaugeThickness = StrokeThickness;
        }

        var trackArc = CreateArc(cx, cy, radius, startAngle, sweepAngle);
        var filledAngle = sweepAngle * Math.Clamp(Percentage / 100.0, 0, 1);
        var gaugeArc = CreateArc(cx, cy, radius, startAngle, filledAngle);

        if (trackArc != null) dc.DrawGeometry(null, _cachedTrackPen, trackArc);
        if (gaugeArc != null) dc.DrawGeometry(null, _cachedGaugePen, gaugeArc);

        if (!string.IsNullOrEmpty(Label) || !string.IsNullOrEmpty(SubLabel))
        {
            var textColor = new SolidColorBrush(GaugeColor);
            textColor.Freeze();

            if (!string.IsNullOrEmpty(Label))
            {
                // Yuzde yazisi yayin TAM ortasinda.
                // DrawText'in y'si metin kutusunun USTUDUR (taban cizgisi degil).
                // Kutu yuksekligi Height = ascent + descent + line gap; fontlarin alt boslugu
                // ust bosluktan buyuk oldugu icin duz Height/2 yazi asagi kayar.
                // Cozum: taban cizgisini (Baseline) daire merkezine oturt, sonra
                // metnin gorsel yuksekliginin yarisini yukari kaydir.
                const double fontSize = 15;
                var brush = new SolidColorBrush(GaugeColor);
                brush.Freeze();
                var ft = new FormattedText(Label, Culture, System.Windows.FlowDirection.LeftToRight,
                    _typeface, fontSize, brush, 96)
                {
                    // TextAlignment.Center + "cx - Width/2" YAZIYI IKI KEZ ortalar:
                    // WPF noktayi metin kutusunun MERKEZI sayar, sonuc yari genislik kadar
                    // sola kayar (olculdu: 92px gostergede 12.5px). Sola hizala, merkezi
                    // kendimiz hesapla.
                    TextAlignment = TextAlignment.Left
                };
                ft.SetFontWeight(FontWeights.Bold);

                // Rakamlarin gercek yuksekligi: taban cizgisinden cap-height kadar yukari.
                // FormattedText.Height'in yarisi degil, glif yuksekliginin yarisi esas alinir.
                var capHeight = fontSize * 0.72;   // mono fontlarda rakam yuksekligi ~%72 em
                var baselineOffset = cy + capHeight / 2;
                var y = baselineOffset - ft.Baseline;
                dc.DrawText(ft, new Point(cx - ft.Width / 2, y));
            }

            if (!string.IsNullOrEmpty(SubLabel))
            {
                var ft = new FormattedText(SubLabel, Culture, System.Windows.FlowDirection.LeftToRight, _typeface, 11, textColor, 96)
                { TextAlignment = TextAlignment.Left };
                dc.DrawText(ft, new Point(cx - ft.Width / 2, cy + 2));
            }
        }
    }

    private static System.Globalization.CultureInfo Culture => System.Globalization.CultureInfo.CurrentCulture;

    private static StreamGeometry? CreateArc(double cx, double cy, double radius, double startAngle, double sweepAngle)
    {
        if (sweepAngle <= 0) return null;

        var isLarge = sweepAngle > 180.0;
        var startRad = startAngle * Math.PI / 180.0;
        var endRad = (startAngle + sweepAngle) * Math.PI / 180.0;

        var x1 = cx + radius * Math.Cos(startRad);
        var y1 = cy + radius * Math.Sin(startRad);
        var x2 = cx + radius * Math.Cos(endRad);
        var y2 = cy + radius * Math.Sin(endRad);

        var arcSize = new Size(radius, radius);

        var geometry = new StreamGeometry();
        using (var ctx = geometry.Open())
        {
            ctx.BeginFigure(new Point(x1, y1), false, false);
            ctx.ArcTo(new Point(x2, y2), arcSize, 0, isLarge, SweepDirection.Clockwise, true, false);
        }
        geometry.Freeze();
        return geometry;
    }
}
