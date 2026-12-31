// P3 .NET desktop probe: WinForms hello (build with `dotnet build` on the
// host-side Windows SDK, then run under windulator-rt).
using System;
using System.Drawing;
using System.Windows.Forms;

static class Program {
    [STAThread]
    static void Main() {
        Console.WriteLine("step0");
        var f = new Form { Text = "WinForms Hello", Width = 320, Height = 200, BackColor = Color.FromArgb(255, 0, 0) };
        Console.WriteLine("step1 form");
        f.Paint += (s, e) => {
            using (var b = new SolidBrush(Color.FromArgb(0, 0, 255))) e.Graphics.FillRectangle(b, 10, 10, 100, 50);
            Console.WriteLine("winforms paint ok");
        };
        f.Shown += (s, e) => { Console.WriteLine("winforms shown ok"); f.Close(); };
        f.HandleCreated += (s, e) => { Console.WriteLine("winforms handle ok"); };
        Application.Run(f);
        Console.WriteLine("winforms done");
    }
}
