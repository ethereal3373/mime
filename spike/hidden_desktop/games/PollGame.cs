// Spike game (C#, Windows Forms): counts the same key and click two ways:
// from window messages, and by asking Windows "is it down right now?" (polling).
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Windows.Forms;
class PollGame : Form {
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern short GetKeyState(int key);
    int messages, polled, state, clicks, angle;
    PollGame() {
        Text = "Spike C# game"; ClientSize = new Size(500, 300); DoubleBuffered = true;
        KeyDown += (s, e) => { if (e.KeyCode == Keys.D) messages++; };
        MouseDown += (s, e) => clicks++;
        var timer = new Timer { Interval = 16 };
        timer.Tick += (s, e) => { angle += 2;
            if ((GetAsyncKeyState(0x44) & 0x8000) != 0) polled++;
            if ((GetKeyState(0x44) & 0x8000) != 0) state++;
            Text = "Spike C# game messages=" + messages + " polled=" + polled + " state=" + state + " clicks=" + clicks; Invalidate(); };
        timer.Start();
    }
    protected override void OnPaint(PaintEventArgs e) { e.Graphics.Clear(Color.White); e.Graphics.FillPie(clicks > 0 ? Brushes.Red : Brushes.Blue, 150, 50, 200, 200, angle, 90); }
    [STAThread] static void Main() { Application.Run(new PollGame()); }
}
