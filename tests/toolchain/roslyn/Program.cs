// P6.1 Roslyn-in-windulator gate source.
using System;
class P {
    static void Main(string[] a) {
        Console.WriteLine("hello from Roslyn csc inside windulator");
        Console.WriteLine("args=" + (a.Length > 0 ? a[0] : "none") + " sum=" + (2 + 3));
    }
}
