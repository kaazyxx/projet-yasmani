// VI Launcher: starts GTA VI (your own Xbox Series dump) with one of the
// translation layers built on this PC (SandBar, Yasmani). C# 5 / .NET Framework 4,
// compiled with the csc.exe that ships with Windows (build.ps1).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace VILauncher
{
    class Engine
    {
        public string Key;
        public string Name;
        public string Author;
        public string Note;
        public string Prefix;      // VICTORY_ or YASMANI_
        public string ExeKey;      // config key of its exe
        public string DefaultExe;
        public string HomeDefault; // its home folder (settings, cache, logs)
        public string Color;
    }

    class Config
    {
        readonly string file;
        readonly Dictionary<string, string> values = new Dictionary<string, string>();

        public Config()
        {
            string dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "VILauncher");
            Directory.CreateDirectory(dir);
            file = Path.Combine(dir, "config.ini");
            if (File.Exists(file))
            {
                foreach (string line in File.ReadAllLines(file))
                {
                    int eq = line.IndexOf('=');
                    if (eq > 0) values[line.Substring(0, eq).Trim()] = line.Substring(eq + 1).Trim();
                }
            }
        }

        public string Get(string key, string fallback)
        {
            string v;
            return values.TryGetValue(key, out v) && v.Length > 0 ? v : fallback;
        }

        public void Set(string key, string value) { values[key] = value ?? ""; }

        public void Save()
        {
            File.WriteAllLines(file, values.Select(kv => kv.Key + "=" + kv.Value).ToArray(), new UTF8Encoding(false));
        }
    }

    public class App
    {
        static readonly string Downloads = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads");
        static readonly string Local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);

        readonly List<Engine> engines = new List<Engine>
        {
            new Engine { Key = "sandbar", Name = "VIctory-SandBar", Author = "SandBar-developer", Prefix = "VICTORY_",
                Note = "Mémoire unifiée (Resizable BAR) · ~44 ms/image mesurés ici en 720p",
                ExeKey = "sandbar_exe", DefaultExe = Path.Combine(Downloads, @"victory-sandbar\target\release\victory.exe"),
                HomeDefault = Path.Combine(Downloads, "sandbar-home"), Color = "#9B4DCA" },
            new Engine { Key = "yasmani", Name = "Projet Yasmani", Author = "kaazyxx", Prefix = "YASMANI_",
                Note = "Optimisé RTX 12 Go (Resizable BAR) · ~30 ms/image mesurés ici en 720p",
                ExeKey = "yasmani_exe", DefaultExe = Path.Combine(Downloads, @"projet-yasmani\target\release\yasmani.exe"),
                HomeDefault = Path.Combine(Local, "yasmani"), Color = "#E0457B" },
        };

        readonly Config cfg = new Config();
        Window win;
        Engine current;

        [STAThread]
        public static void Main(string[] args)
        {
            var app = new Application();
            var me = new App();
            Window w = me.Build();
            // `--snapshot <png> [settings]`: renders the window off screen into a picture and quits (for checking the look).
            if (args.Length >= 2 && args[0] == "--snapshot")
            {
                string png = args[1];
                if (args.Length >= 3 && args[2] == "settings") me.ShowTab(false);
                if (args.Length >= 3 && args[2] == "options") me.ShowOptions();
                w.WindowStartupLocation = WindowStartupLocation.Manual;
                w.Left = -20000;
                w.ShowInTaskbar = false;
                w.ContentRendered += (s, e) =>
                {
                    var root = (FrameworkElement)w.Content;
                    var rtb = new RenderTargetBitmap((int)root.ActualWidth, (int)root.ActualHeight, 96, 96, PixelFormats.Pbgra32);
                    rtb.Render(root);
                    var enc = new PngBitmapEncoder();
                    enc.Frames.Add(BitmapFrame.Create(rtb));
                    using (var f = File.Create(png)) enc.Save(f);
                    app.Shutdown();
                };
            }
            app.Run(w);
        }

        T Find<T>(string name) where T : class { return win.FindName(name) as T; }

        string GameDir { get { return cfg.Get("game_dir", Path.Combine(Downloads, "Gta6")); } }
        string SavesDir { get { return cfg.Get("saves_dir", Path.Combine(Local, @"victory\data")); } }
        bool ShareSaves { get { return cfg.Get("share_saves", "1") == "1"; } }
        string ExeOf(Engine e) { return cfg.Get(e.ExeKey, e.DefaultExe); }
        string HomeOf(Engine e) { return cfg.Get(e.Key + "_home", e.HomeDefault); }

        Window Build()
        {
            string xaml;
            using (var s = typeof(App).Assembly.GetManifestResourceStream("Window.xaml"))
            using (var r = new StreamReader(s, Encoding.UTF8)) xaml = r.ReadToEnd();
            win = (Window)XamlReader.Parse(xaml);

            // The title's own art from the dump (never shipped with the launcher).
            SetImage("Art", Path.Combine(GameDir, "xbs_splash.png"));
            SetImage("GameIcon", Path.Combine(GameDir, "xbs_logo_150.png"));
            SetImage("Logo", Path.Combine(GameDir, "xbs_logo_480.png"));
            string iconPath = Path.Combine(GameDir, "xbs_logo_44.png");
            if (File.Exists(iconPath)) win.Icon = Load(iconPath);

            // Window chrome of our own.
            Find<FrameworkElement>("TitleBar").MouseLeftButtonDown += (s, e) => { if (e.ClickCount == 2) ToggleMax(); else win.DragMove(); };
            Find<Button>("MinBtn").Click += (s, e) => win.WindowState = WindowState.Minimized;
            Find<Button>("MaxBtn").Click += (s, e) => ToggleMax();
            Find<Button>("CloseBtn").Click += (s, e) => win.Close();

            // Tabs.
            Find<Button>("TabGame").Click += (s, e) => ShowTab(true);
            Find<Button>("TabSettings").Click += (s, e) => ShowTab(false);
            Find<Button>("TabOptions").Click += (s, e) => ShowOptions();
            SetupOptions();

            // Engines in the sidebar.
            var list = Find<StackPanel>("EngineList");
            foreach (var engine in engines) list.Children.Add(EngineRow(engine));
            string picked = cfg.Get("engine", "yasmani");
            Select(engines.FirstOrDefault(x => x.Key == picked) ?? engines[0]);

            Find<TextBox>("Search").TextChanged += (s, e) =>
            {
                string q = Find<TextBox>("Search").Text.Trim().ToLowerInvariant();
                Find<FrameworkElement>("GameRow").Visibility =
                    q.Length == 0 || "grand theft auto vi gta 6".Contains(q) ? Visibility.Visible : Visibility.Collapsed;
            };

            Find<Button>("Launch").Click += (s, e) => Launch();
            var more = Find<Button>("More");
            more.Click += (s, e) => { more.ContextMenu.PlacementTarget = more; more.ContextMenu.IsOpen = true; };
            Menu("OpenGame", () => Open(GameDir));
            Menu("OpenSaves", () => Open(SavesDir));
            Menu("OpenLogs", () => Open(Path.Combine(HomeOf(current), "logs")));
            Menu("OpenEngineSettings", () =>
            {
                string f = Path.Combine(HomeOf(current), current.Key == "yasmani" ? "yasmani-settings.txt" : "victory-settings.txt");
                if (!File.Exists(f)) { Directory.CreateDirectory(HomeOf(current)); File.WriteAllText(f, ""); }
                Process.Start("notepad.exe", "\"" + f + "\"");
            });

            // Settings page.
            Find<TextBox>("SetGameDir").Text = GameDir;
            Find<TextBox>("SetSandbar").Text = ExeOf(engines[0]);
            Find<TextBox>("SetYasmani").Text = ExeOf(engines[1]);
            Find<TextBox>("SetSaves").Text = SavesDir;
            Find<CheckBox>("SetShare").IsChecked = ShareSaves;
            Find<Button>("SaveSettings").Click += (s, e) =>
            {
                cfg.Set("game_dir", Find<TextBox>("SetGameDir").Text.Trim());
                cfg.Set("sandbar_exe", Find<TextBox>("SetSandbar").Text.Trim());
                cfg.Set("yasmani_exe", Find<TextBox>("SetYasmani").Text.Trim());
                cfg.Set("saves_dir", Find<TextBox>("SetSaves").Text.Trim());
                cfg.Set("share_saves", Find<CheckBox>("SetShare").IsChecked == true ? "1" : "0");
                cfg.Save();
                SetImage("Art", Path.Combine(GameDir, "xbs_splash.png"));
                Select(current);
                Status("Paramètres enregistrés.");
            };

            ShowTab(true);
            return win;
        }

        void Menu(string name, Action act)
        {
            var item = win.FindName(name) as MenuItem;
            if (item != null) item.Click += (s, e) => act();
        }

        void ToggleMax() { win.WindowState = win.WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized; }

        void ShowTab(bool game) { ShowPage(game ? 0 : 2); }

        void ShowOptions() { LoadOptions(); ShowPage(1); }

        void ShowPage(int page)
        {
            string[] pages = { "GamePage", "OptionsPage", "SettingsPage" };
            string[] lines = { "TabGameLine", "TabOptionsLine", "TabSettingsLine" };
            for (int i = 0; i < 3; i++)
            {
                Find<FrameworkElement>(pages[i]).Visibility = i == page ? Visibility.Visible : Visibility.Collapsed;
                Find<FrameworkElement>(lines[i]).Visibility = i == page ? Visibility.Visible : Visibility.Hidden;
            }
        }

        // ---- Options: the engine's settings file (what its F1 menu saves), the same keys for both.
        static readonly string[][] DlssChoices = {
            new[] { "off", "Désactivé (rendu 720p du jeu)" }, new[] { "quality", "Qualité" }, new[] { "balanced", "Équilibré" },
            new[] { "performance", "Performance" }, new[] { "ultraperformance", "Ultra performance" } };
        static readonly string[][] FramegenChoices = {
            new[] { "0", "Désactivée" }, new[] { "2", "×2 (recommandé)" }, new[] { "3", "×3" }, new[] { "4", "×4" } };
        static readonly string[][] ConsoleChoices = {
            new[] { "series-s", "Series S (le plus fluide)" }, new[] { "series-x", "Series X (plus beau, plus lourd)" } };
        static readonly string[][] FpsChoices = {
            new[] { "1000", "Illimité" }, new[] { "60", "60 (le plus stable)" }, new[] { "30", "30" } };
        static readonly string[][] VramChoices = {
            new[] { "", "Automatique" }, new[] { "11000", "11 Go" }, new[] { "10000", "10 Go (si d'autres programmes sont ouverts)" }, new[] { "8000", "8 Go" } };

        string SettingsFile(Engine e)
        {
            return Path.Combine(HomeOf(e), e.Key == "yasmani" ? "yasmani-settings.txt" : "victory-settings.txt");
        }

        static void Fill(ComboBox box, string[][] choices)
        {
            box.Items.Clear();
            foreach (var c in choices) box.Items.Add(new ComboBoxItem { Content = c[1], Tag = c[0] });
        }

        static void Pick(ComboBox box, string value)
        {
            foreach (ComboBoxItem item in box.Items)
                if ((string)item.Tag == value) { box.SelectedItem = item; return; }
            box.SelectedIndex = 0;
        }

        static string Picked(ComboBox box)
        {
            var item = box.SelectedItem as ComboBoxItem;
            return item == null ? "" : (string)item.Tag;
        }

        void SetupOptions()
        {
            Fill(Find<ComboBox>("OptDlss"), DlssChoices);
            Fill(Find<ComboBox>("OptFramegen"), FramegenChoices);
            Fill(Find<ComboBox>("OptConsole"), ConsoleChoices);
            Fill(Find<ComboBox>("OptFps"), FpsChoices);
            Fill(Find<ComboBox>("OptVram"), VramChoices);
            Find<Button>("SaveOptions").Click += (s, e) => SaveOptions();
            Find<Button>("ClearShaders").Click += (s, e) => ClearShaderCache();
        }

        Dictionary<string, string> ReadSettings(Engine e)
        {
            var d = new Dictionary<string, string>();
            string f = SettingsFile(e);
            if (!File.Exists(f)) return d;
            foreach (string line in File.ReadAllLines(f))
            {
                int eq = line.IndexOf('=');
                if (eq > 0 && !line.TrimStart().StartsWith("#")) d[line.Substring(0, eq).Trim()] = line.Substring(eq + 1).Trim();
            }
            return d;
        }

        void LoadOptions()
        {
            var e = current;
            var d = ReadSettings(e);
            Func<string, string, string> get = (k, def) => { string v; return d.TryGetValue(e.Prefix + k, out v) && v.Length > 0 ? v : def; };
            Find<TextBlock>("OptEngine").Text = "Pour " + e.Name + " · enregistré dans " + SettingsFile(e) + " · le menu F1 du jeu modifie le même fichier.";
            Pick(Find<ComboBox>("OptDlss"), get("MENU_DLSS", "off"));
            Pick(Find<ComboBox>("OptFramegen"), get("MENU_FRAMEGEN", "0"));
            Pick(Find<ComboBox>("OptConsole"), get("MENU_CONSOLE", "series-s"));
            Pick(Find<ComboBox>("OptFps"), get("MENU_FPS", "1000"));
            Pick(Find<ComboBox>("OptVram"), get("VRAM_BUDGET_MB", ""));
            Find<CheckBox>("OptPreload").IsChecked = cfg.Get(e.Key + "_preload", "0") == "1";
            Find<CheckBox>("OptZrox").IsChecked = cfg.Get("zrox", "0") == "1";
            Find<TextBlock>("OptStatus").Text = "";
        }

        void SaveOptions()
        {
            var e = current;
            var wanted = new Dictionary<string, string>
            {
                { e.Prefix + "MENU_DLSS", Picked(Find<ComboBox>("OptDlss")) },
                { e.Prefix + "MENU_FRAMEGEN", Picked(Find<ComboBox>("OptFramegen")) },
                { e.Prefix + "MENU_CONSOLE", Picked(Find<ComboBox>("OptConsole")) },
                { e.Prefix + "MENU_FPS", Picked(Find<ComboBox>("OptFps")) },
                { e.Prefix + "VRAM_BUDGET_MB", Picked(Find<ComboBox>("OptVram")) },
            };
            // The Series S scene size follows the DLSS mode (the F1 menu keeps the two matched).
            string dlss = wanted[e.Prefix + "MENU_DLSS"];
            wanted[e.Prefix + "MENU_S_RES"] = dlss == "quality" ? "720" : dlss == "balanced" ? "626" : dlss == "performance" ? "540" : dlss == "ultraperformance" ? "360" : "720";
            string f = SettingsFile(e);
            Directory.CreateDirectory(Path.GetDirectoryName(f));
            var lines = File.Exists(f) ? File.ReadAllLines(f).ToList() : new List<string> { "# Saved by the F1 menu; applied over the play settings at every start (an empty value: unset)." };
            foreach (var kv in wanted)
            {
                int at = lines.FindIndex(l => l.StartsWith(kv.Key + "="));
                // An empty value removes the line (back to the engine's own default).
                if (kv.Value.Length == 0) { if (at >= 0) lines.RemoveAt(at); continue; }
                if (at >= 0) lines[at] = kv.Key + "=" + kv.Value; else lines.Add(kv.Key + "=" + kv.Value);
            }
            File.WriteAllLines(f, lines.ToArray(), new UTF8Encoding(false));
            cfg.Set(e.Key + "_preload", Find<CheckBox>("OptPreload").IsChecked == true ? "1" : "0");
            cfg.Set("zrox", Find<CheckBox>("OptZrox").IsChecked == true ? "1" : "0");
            cfg.Save();
            Find<TextBlock>("OptStatus").Text = "Enregistré. S'applique au prochain lancement.";
        }

        void ClearShaderCache()
        {
            var e = current;
            if (MessageBox.Show("Supprimer les shaders déjà préparés pour " + e.Name + " ?\nLe prochain lancement saccadera le temps de les refaire.",
                "VI Launcher", MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
            try
            {
                var psi = new ProcessStartInfo(ExeOf(e), e.Key == "yasmani" ? "clear-shaders" : "clear-shaders") { UseShellExecute = false, CreateNoWindow = true };
                psi.EnvironmentVariables[e.Prefix + "HOME"] = HomeOf(e);
                var p = Process.Start(psi);
                p.WaitForExit(60000);
                Find<TextBlock>("OptStatus").Text = p.ExitCode == 0 ? "Cache des shaders vidé." : "Le moteur a répondu avec le code " + p.ExitCode + ".";
            }
            catch (Exception ex) { Find<TextBlock>("OptStatus").Text = "Impossible : " + ex.Message; }
        }

        static BitmapImage Load(string path)
        {
            var b = new BitmapImage();
            b.BeginInit();
            b.CacheOption = BitmapCacheOption.OnLoad;
            b.UriSource = new Uri(path);
            b.EndInit();
            b.Freeze();
            return b;
        }

        void SetImage(string name, string path)
        {
            var img = win.FindName(name) as Image;
            if (img == null) return;
            try { img.Source = File.Exists(path) ? Load(path) : null; } catch { img.Source = null; }
        }

        UIElement EngineRow(Engine e)
        {
            var row = new Border { CornerRadius = new CornerRadius(10), Padding = new Thickness(10, 8, 10, 8), Margin = new Thickness(0, 0, 0, 6),
                Cursor = Cursors.Hand, Tag = e, Background = Brushes.Transparent };
            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(48) });
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            var badge = new Border { Width = 38, Height = 38, CornerRadius = new CornerRadius(8),
                Background = (Brush)new BrushConverter().ConvertFromString(e.Color), HorizontalAlignment = HorizontalAlignment.Left };
            badge.Child = new TextBlock { Text = InitialOf(e),
                Foreground = Brushes.White, FontSize = 18, FontWeight = FontWeights.Bold,
                HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            grid.Children.Add(badge);
            var texts = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
            texts.Children.Add(new TextBlock { Text = e.Name, Foreground = Brushes.White, FontSize = 16, FontWeight = FontWeights.SemiBold });
            texts.Children.Add(new TextBlock { Text = "par " + e.Author, Foreground = new SolidColorBrush(Color.FromRgb(0xB8, 0xA6, 0xC4)), FontSize = 12 });
            Grid.SetColumn(texts, 1);
            grid.Children.Add(texts);
            row.Child = grid;
            row.MouseLeftButtonUp += (s, ev) => Select(e);
            row.MouseEnter += (s, ev) => { if (current != e) row.Background = new SolidColorBrush(Color.FromArgb(0x22, 0xFF, 0xFF, 0xFF)); };
            row.MouseLeave += (s, ev) => { if (current != e) row.Background = Brushes.Transparent; };
            return row;
        }

        static string InitialOf(Engine e) { return e.Key == "sandbar" ? "S" : e.Key == "yasmani" ? "Y" : e.Name.Substring(0, 1); }

        void Select(Engine e)
        {
            current = e;
            cfg.Set("engine", e.Key);
            cfg.Save();
            foreach (Border row in Find<StackPanel>("EngineList").Children)
            {
                bool on = row.Tag == e;
                row.Background = on ? new SolidColorBrush(Color.FromArgb(0x33, 0xFF, 0xFF, 0xFF)) : Brushes.Transparent;
                row.BorderBrush = on ? (Brush)new BrushConverter().ConvertFromString("#FF2D8A") : Brushes.Transparent;
                row.BorderThickness = new Thickness(on ? 2 : 0, 0, 0, 0);
            }
            Find<TextBlock>("EngineName").Text = "Moteur : " + e.Name;
            Find<TextBlock>("EngineNote").Text = e.Note;
            bool found = File.Exists(ExeOf(e));
            bool game = File.Exists(Path.Combine(GameDir, "game_scarlett_master.exe"));
            Find<Button>("Launch").IsEnabled = found && game;
            Status(!game ? "Jeu introuvable : vérifie le dossier dans PARAMÈTRES."
                : !found ? "Moteur pas encore compilé : " + ExeOf(e)
                : "Prêt.");
        }

        void Status(string text) { Find<TextBlock>("Status").Text = text; }

        static void Open(string dir)
        {
            if (Directory.Exists(dir)) Process.Start("explorer.exe", "\"" + dir + "\"");
            else MessageBox.Show("Ce dossier n'existe pas encore :\n" + dir, "VI Launcher");
        }

        void Launch()
        {
            Engine e = current;
            string exe = ExeOf(e);
            string game = Path.Combine(GameDir, "game_scarlett_master.exe");
            string running = e.Key == "yasmani" ? "yasmani" : "victory";
            if (Process.GetProcessesByName(running).Length > 0)
            {
                if (MessageBox.Show("Le jeu tourne déjà. En lancer un autre quand même ?", "VI Launcher",
                    MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
            }
            bool preload = cfg.Get(e.Key + "_preload", "0") == "1";
            // Z-ROX reads the game's own keyboard table: the game must see a real keyboard
            // (mouse and keyboard mode), not only the pad the keys drive.
            bool withZrox = cfg.Get("zrox", "0") == "1";
            string extra = (preload ? " --preload" : "") + (withZrox ? " --set " + e.Prefix + "MNK=1" : "");
            var psi = new ProcessStartInfo(exe, "play \"" + game + "\"" + extra)
            {
                UseShellExecute = false,
                WorkingDirectory = Path.GetDirectoryName(exe),
            };
            // `play` clears its own switches from the environment; these paths are kept.
            foreach (var key in psi.EnvironmentVariables.Keys.Cast<string>().ToList())
                if (key.StartsWith("VICTORY_", StringComparison.OrdinalIgnoreCase) || key.StartsWith("YASMANI_", StringComparison.OrdinalIgnoreCase))
                    psi.EnvironmentVariables.Remove(key);
            psi.EnvironmentVariables[e.Prefix + "HOME"] = HomeOf(e);
            if (ShareSaves) psi.EnvironmentVariables[e.Prefix + "DATA_DIR"] = SavesDir;
            psi.EnvironmentVariables[e.Prefix + "LOG"] = "warn";
            try
            {
                Directory.CreateDirectory(HomeOf(e));
                Process.Start(psi);
                // Z-ROX waits for the game by itself, then puts its menu in (F4).
                string zrox = cfg.Get("zrox_exe", Path.Combine(Downloads, @"VILauncher\Z-ROX\Z-ROX.exe"));
                if (cfg.Get("zrox", "0") == "1" && File.Exists(zrox))
                    Process.Start(new ProcessStartInfo(zrox) { WorkingDirectory = Path.GetDirectoryName(zrox), WindowStyle = ProcessWindowStyle.Minimized });
                Status("Lancé avec " + e.Name + ". Le premier lancement prépare les shaders : ça peut prendre plusieurs minutes.");
                win.WindowState = WindowState.Minimized;
            }
            catch (Exception ex)
            {
                MessageBox.Show("Impossible de lancer " + exe + "\n\n" + ex.Message, "VI Launcher", MessageBoxButton.OK, MessageBoxImage.Error);
            }
        }
    }
}
