// P3 .NET desktop probe: WPF hello (no XAML; code-only Window with a
// TextBlock).  Built with the host .NET 8 SDK (WindowsDesktop targeting pack)
// and run under windulator-rt through the guest dotnet.exe.
using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

static class Program {
    [STAThread]
    static void Main() {
      try {
        var app = new Application();
        var win = new Window { Title = "WPF Hello", Width = 320, Height = 200 };
        win.Content = new Border {
            Background = new SolidColorBrush(Color.FromRgb(255, 0, 0)),
            Child = new TextBlock { Text = "hello wpf", Foreground = Brushes.White, FontSize = 20 }
        };
        win.Loaded += (s, e) => { Console.WriteLine("wpf loaded ok"); };
        win.ContentRendered += (s, e) => { Console.WriteLine("wpf rendered ok"); win.Close(); };
        app.Run(win);
        Console.WriteLine("wpf done");
      } catch (Exception ex) {
        Console.WriteLine("WPF-EX: " + ex.ToString());
      }
    }
}
