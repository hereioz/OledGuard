using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Windows.Media.Imaging;

namespace OledGuard
{
    /// <summary>Draws the app logo (gradient ring with a glowing core) at any size.</summary>
    internal static class IconFactory
    {
        static readonly Color Violet = Color.FromArgb(139, 92, 246);
        static readonly Color Cyan = Color.FromArgb(34, 211, 238);

        public static Bitmap Render(int size)
        {
            var bmp = new Bitmap(size, size, PixelFormat.Format32bppArgb);
            using var g = Graphics.FromImage(bmp);
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.Clear(Color.Transparent);

            float pad = size * 0.03f;
            var outer = new RectangleF(pad, pad, size - 2 * pad, size - 2 * pad);
            using (var grad = new LinearGradientBrush(outer, Violet, Cyan, 45f))
                g.FillEllipse(grad, outer);

            var inner = RectangleF.Inflate(outer, -size * 0.17f, -size * 0.17f);
            using (var dark = new SolidBrush(Color.FromArgb(11, 13, 18)))
                g.FillEllipse(dark, inner);

            var core = RectangleF.Inflate(outer, -size * 0.34f, -size * 0.34f);
            using (var grad = new LinearGradientBrush(core, Cyan, Violet, 45f))
                g.FillEllipse(grad, core);

            return bmp;
        }

        public static Icon CreateIcon(int size)
        {
            using var bmp = Render(size);
            IntPtr h = bmp.GetHicon();
            var icon = (Icon)Icon.FromHandle(h).Clone();
            Native.DestroyIcon(h);
            return icon;
        }

        public static BitmapSource CreateImage(int size)
        {
            using var bmp = Render(size);
            using var ms = new MemoryStream();
            bmp.Save(ms, ImageFormat.Png);
            ms.Position = 0;
            var img = new BitmapImage();
            img.BeginInit();
            img.CacheOption = BitmapCacheOption.OnLoad;
            img.StreamSource = ms;
            img.EndInit();
            img.Freeze();
            return img;
        }

        /// <summary>Writes a multi-size .ico (PNG-compressed entries). Used once to produce the exe icon.</summary>
        public static void WriteIco(string path, params int[] sizes)
        {
            var pngs = new List<byte[]>();
            foreach (int s in sizes)
            {
                using var bmp = Render(s);
                using var ms = new MemoryStream();
                bmp.Save(ms, ImageFormat.Png);
                pngs.Add(ms.ToArray());
            }

            using var fs = File.Create(path);
            using var w = new BinaryWriter(fs);
            w.Write((ushort)0); w.Write((ushort)1); w.Write((ushort)sizes.Length);
            int offset = 6 + 16 * sizes.Length;
            for (int i = 0; i < sizes.Length; i++)
            {
                w.Write((byte)(sizes[i] >= 256 ? 0 : sizes[i]));
                w.Write((byte)(sizes[i] >= 256 ? 0 : sizes[i]));
                w.Write((byte)0); w.Write((byte)0);
                w.Write((ushort)1); w.Write((ushort)32);
                w.Write(pngs[i].Length); w.Write(offset);
                offset += pngs[i].Length;
            }
            foreach (var p in pngs) w.Write(p);
        }
    }
}
