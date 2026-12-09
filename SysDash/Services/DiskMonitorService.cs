using System.IO;

namespace SysDash.Services;

public sealed record DiskInfo(string Letter, string Label, float UsedGb, float TotalGb, float Percent)
{
    public string DisplayName =>
        string.IsNullOrWhiteSpace(Label) ? $"{Letter}" : $"{Letter} · {Label}";
}

/// <summary>
/// Disk doluluklari. WMI'ya her turda gidilmez: sabit disk listesi bir kez cozulur,
/// doluluk DriveInfo'dan okunur (WMI'ya gore ~100x ucuz), 5 turda bir tazelenir.
/// </summary>
public class DiskMonitorService
{
    private const int RefreshEveryTicks = 5;
    private readonly List<DiskInfo> _disks = new();
    private List<UnmountedPartitionService.RawPartition>? _linuxParts;
    private int _tick;

    public IReadOnlyList<DiskInfo> Disks => _disks;

    public void Refresh()
    {
        if (_tick++ % RefreshEveryTicks != 0 && _disks.Count > 0) return;

        try
        {
            var list = new List<DiskInfo>();
            foreach (var drive in DriveInfo.GetDrives())
            {
                if (!drive.IsReady) continue;
                if (drive.DriveType is not (DriveType.Fixed or DriveType.Removable)) continue;
                if (drive.TotalSize <= 0) continue;

                var total = drive.TotalSize / 1024f / 1024f / 1024f;
                var free = drive.TotalFreeSpace / 1024f / 1024f / 1024f;
                // Sistem kurtarma bolumleri (<=1 GB) panele girmesin.
                if (total < 2) continue;

                var used = total - free;
                list.Add(new DiskInfo(
                    drive.Name.TrimEnd('\\'),
                    string.IsNullOrWhiteSpace(drive.VolumeLabel) ? "" : drive.VolumeLabel,
                    used, total, total > 0 ? used / total * 100f : 0));
            }

            // Surucu harfi olmayan bolumler (ornegin Linux kurulumu) ayrica eklenir.
            // Doluluk okumak yonetici hakki ister; UAC istemi cikarmiyoruz, bu yuzden
            // bolum yalnizca boyutuyla listelenir (Percent = -1 -> bar cizilmez).
            if (_linuxParts == null)
            {
                _linuxParts = UnmountedPartitionService.FindLinuxPartitions();
                Log.Info($"Harfsiz Linux bolumu: {_linuxParts.Count} adet.");
            }

            foreach (var part in _linuxParts)
            {
                var sizeGb = (float)(part.Size / 1024.0 / 1024 / 1024);
                list.Add(new DiskInfo($"Linux {sizeGb:F0}GB", "ext4", 0, sizeGb, -1));
            }

            _disks.Clear();
            _disks.AddRange(list.OrderBy(d => d.Letter, StringComparer.OrdinalIgnoreCase));
        }
        catch (Exception ex)
        {
            Log.Warn("Disk bilgisi okunamadi.", ex);
        }
    }
}
