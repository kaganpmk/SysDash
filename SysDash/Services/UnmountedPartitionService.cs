using System.Management;

namespace SysDash.Services;

/// <summary>
/// Surucu harfi olmayan bolumleri (ornegin Linux ext4 kurulumlari, Windows'ta gorunmez)
/// listeler.
///
/// Windows bu bolumlere mektup vermedigi icin normal API'ler (DriveInfo) erisemez.
/// Doluluk okumak ham disk erisimi ve YONETICI hakki ister; bu uygulama UAC istemi
/// cikarmaz, bu yuzden bolum yalnizca boyutuyla gosterilir (doluluk yok).
/// </summary>
public static class UnmountedPartitionService
{
    /// <summary>GPT turu: Linux filesystem data.</summary>
    private const string LinuxGptType = "0fc63daf-8483-4772-8e79-3d69d8477de4";

    public sealed record RawPartition(int DiskNumber, int PartitionNumber, ulong Size, ulong Offset);

    /// <summary>Harfsiz Linux bolumlerini listeler (yonetici gerektirmez).</summary>
    public static List<RawPartition> FindLinuxPartitions()
    {
        var result = new List<RawPartition>();
        try
        {
            using var searcher = new ManagementObjectSearcher(
                @"root\Microsoft\Windows\Storage",
                "SELECT DiskNumber, PartitionNumber, Size, Offset, GptType FROM MSFT_Partition");

            foreach (ManagementBaseObject mo in searcher.Get())
            {
                var gpt = mo["GptType"]?.ToString()?.Trim();
                if (gpt == null || !gpt.Trim('{', '}').Equals(LinuxGptType, StringComparison.OrdinalIgnoreCase))
                    continue;

                result.Add(new RawPartition(
                    Convert.ToInt32(mo["DiskNumber"]),
                    Convert.ToInt32(mo["PartitionNumber"]),
                    Convert.ToUInt64(mo["Size"]),
                    Convert.ToUInt64(mo["Offset"])));
            }
        }
        catch (Exception ex)
        {
            Log.Warn("Linux bolumleri listelenemedi.", ex);
        }

        return result;
    }
}
