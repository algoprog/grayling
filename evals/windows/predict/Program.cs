// What Windows' text prediction suggests, asked as the touch keyboard asks it: Windows.Data.Text.TextPredictionGenerator.
//
//   predict run  --texts texts.jsonl --out records.jsonl --meta meta.json [--langs en,es] [--shard 0/1] [--limit N] [--max 3] [--prev 4]
//   predict diag --out diag.txt            what the generator does on this computer (languages, options, a few samples)
//   predict ocr  image.png [more.png ...]  the text Windows' own OCR reads in pictures (used to check the Edge grey text)
//
// `run` asks, for every n = 0 … len − 1, what the generator suggests after the first n characters of every text: the completions of the
// word being typed (GetCandidatesAsync with the words before it), or the next word when nothing of it is typed (GetNextWordCandidatesAsync).
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using Windows.Data.Text;

static class Program {
    // The language of a text -> the tag asked of Windows.
    static readonly Dictionary<string, string> Tags = new() {
        ["en"] = "en-US", ["es"] = "es-ES", ["de"] = "de-DE", ["fr"] = "fr-FR", ["pt"] = "pt-BR", ["it"] = "it-IT", ["el"] = "el-GR", ["pl"] = "pl-PL", ["tr"] = "tr-TR",
    };

    static string Arg(string[] a, string name, string def = null) {
        int i = Array.IndexOf(a, "--" + name);
        return i >= 0 && i + 1 < a.Length ? a[i + 1] : def;
    }

    static async Task<int> Main(string[] args) {
        Console.OutputEncoding = new UTF8Encoding(false);
        if (args.Length == 0) { Console.Error.WriteLine("predict run|diag|ocr"); return 2; }
        try {
            switch (args[0]) {
                case "diag": return await Diag(args);
                case "run": return await Run(args);
                case "ocr": return await Ocr(args);
                case "strips": return await Strips(args);
                case "boxes": return await Boxes(args);
            }
        } catch (Exception e) { Console.Error.WriteLine(e); return 1; }
        return 2;
    }

    // ---- the word being typed and the words before it -------------------------------------------

    static bool WordChar(char c) => char.IsLetterOrDigit(c) || char.GetUnicodeCategory(c) is System.Globalization.UnicodeCategory.NonSpacingMark;

    /// The prefix split into (words before, the word being typed). A word is letters and digits, with an apostrophe inside it.
    static (List<string> before, string partial) Split(string prefix) {
        int e = prefix.Length, s = e;
        while (s > 0 && (WordChar(prefix[s - 1]) || (prefix[s - 1] == '\'' && s > 1 && WordChar(prefix[s - 2])))) s--;
        string partial = prefix.Substring(s);
        // the words of the current sentence before it
        string head = prefix.Substring(0, s);
        int cut = Math.Max(Math.Max(head.LastIndexOf('.'), head.LastIndexOf('?')), head.LastIndexOf('!'));
        if (cut >= 0) head = head.Substring(cut + 1);
        var words = new List<string>();
        foreach (Match m in Regex.Matches(head, @"[\p{L}\p{M}\p{N}]+(?:'[\p{L}\p{M}\p{N}]+)*")) words.Add(m.Value);
        return (words, partial);
    }

    sealed class Gen {
        public TextPredictionGenerator G;
        public string Tag;
        public int Max, Prev, Renewed, Failures;
        public async Task<List<string>> Ask(string prefix) {
            Exception last = null;
            for (int attempt = 0; attempt < 8; attempt++) {
                try { return await Ask1(prefix); }
                catch (Exception e) {
                    // a call can fail for a moment (0x87b20809 was seen right after another process had been failing): wait, a new generator
                    last = e; Failures++;
                    if (Failures <= 3) Console.WriteLine($"call failed at '{prefix}' (try {attempt}): {e.GetType().Name} 0x{e.HResult:x8} {e.Message} | {e.StackTrace?.Split('\n')[0]}");
                    await Task.Delay(250 * (attempt + 1));
                    G = new TextPredictionGenerator(Tag); Renewed++;
                }
            }
            throw new Exception($"at '{prefix}': {last.GetType().Name} 0x{last.HResult:x8} after 8 tries", last);
        }
        async Task<List<string>> Ask1(string prefix) {
            var (before, partial) = Split(prefix);
            var prev = before.Count > Prev ? before.GetRange(before.Count - Prev, Prev) : before;
            IReadOnlyList<string> r;
            if (partial.Length == 0) r = await G.GetNextWordCandidatesAsync((uint)Max, prev);
            else r = await G.GetCandidatesAsync(partial, (uint)Max, TextPredictionOptions.Predictions, prev);
            var s = new List<string>();
            foreach (var c in r) if (!string.IsNullOrWhiteSpace(c) && c != partial && !s.Contains(c)) s.Add(c);
            return s;
        }
    }

    static string Version() {
        using var k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        return $"{k?.GetValue("ProductName")} {k?.GetValue("DisplayVersion")} build {k?.GetValue("CurrentBuild")}.{k?.GetValue("UBR")}";
    }

    // ---- run -------------------------------------------------------------------------------------

    static async Task<int> Run(string[] a) {
        var texts = new List<(string id, string set, string lang, string text)>();
        foreach (var line in File.ReadLines(Arg(a, "texts"), Encoding.UTF8)) {
            if (string.IsNullOrWhiteSpace(line)) continue;
            var j = JsonDocument.Parse(line).RootElement;
            texts.Add((j.GetProperty("id").GetString(), j.GetProperty("set").GetString(), j.GetProperty("lang").GetString(), j.GetProperty("text").GetString()));
        }
        var langs = (Arg(a, "langs") ?? string.Join(",", Tags.Keys)).Split(',', StringSplitOptions.RemoveEmptyEntries);
        var sh = (Arg(a, "shard", "0/1")).Split('/');
        int si = int.Parse(sh[0]), sn = int.Parse(sh[1]), limit = int.Parse(Arg(a, "limit", "0"));
        int max = int.Parse(Arg(a, "max", "3")), prev = int.Parse(Arg(a, "prev", "4"));
        var meta = new Dictionary<string, object> { ["windows"] = Version(), ["max"] = max, ["prev"] = prev };
        try { meta["msTextPrediction.dll"] = System.Diagnostics.FileVersionInfo.GetVersionInfo(Path.Combine(Environment.SystemDirectory, "msTextPrediction.dll")).FileVersion; } catch { }
        meta["runner"] = (Environment.GetEnvironmentVariable("ImageOS") ?? "") + " " + (Environment.GetEnvironmentVariable("ImageVersion") ?? "");
        try { meta["dotnet"] = Environment.Version.ToString(); } catch { }
        var langInfo = new Dictionary<string, object>();
        using var o = new StreamWriter(Arg(a, "out"), false, new UTF8Encoding(false)) { NewLine = "\n" };
        var enc = new System.Text.Json.JsonSerializerOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
        int total = 0, renewed = 0;
        foreach (var lang in langs) {
            var g = new TextPredictionGenerator(Tags[lang]);
            langInfo[lang] = new { tag = Tags[lang], resolved = g.ResolvedLanguage };
            Console.WriteLine($"{lang}: {Tags[lang]} resolved={g.ResolvedLanguage}");
            if (string.IsNullOrEmpty(g.ResolvedLanguage) || !g.ResolvedLanguage.StartsWith(Tags[lang].Substring(0, 2), StringComparison.OrdinalIgnoreCase)) { Console.WriteLine($"{lang}: not available"); continue; }
            var gen = new Gen { G = g, Tag = Tags[lang], Max = max, Prev = prev };
            int k = 0;
            foreach (var t in texts.Where(t => t.lang == lang)) {
                if (k++ % sn != si) continue;
                if (limit > 0 && k > limit) break;
                var sb = new StringBuilder();
                try {
                    for (int n = 0; n < t.text.Length; n++) {
                        var s = await gen.Ask(t.text.Substring(0, n));
                        sb.Append(JsonSerializer.Serialize(new { id = t.id, n, s }, enc)).Append('\n');
                    }
                    o.Write(sb.ToString());
                    total += t.text.Length;
                } catch (Exception e) {
                    o.Write(JsonSerializer.Serialize(new { id = t.id, error = e.Message }, enc) + "\n");
                }
            }
            Console.WriteLine($"{lang}: done, {total} states so far, failed calls {gen.Failures}");
            renewed += gen.Renewed;
        }
        meta["languages"] = langInfo; meta["generator_renewed"] = renewed; meta["states"] = total;
        File.WriteAllText(Arg(a, "meta"), JsonSerializer.Serialize(meta, new JsonSerializerOptions { WriteIndented = true }));
        return 0;
    }

    // ---- diag ------------------------------------------------------------------------------------

    static async Task<int> Diag(string[] a) {
        using var o = new StreamWriter(Arg(a, "out", "diag.txt"), false, new UTF8Encoding(false));
        void W(string s) { Console.WriteLine(s); o.WriteLine(s); o.Flush(); }
        W("Windows: " + Version());
        W("TextPredictionOptions: " + string.Join(", ", Enum.GetNames<TextPredictionOptions>().Select(n => n + "=" + (int)Enum.Parse<TextPredictionOptions>(n))));
        foreach (var kv in Tags) {
            try {
                var g = new TextPredictionGenerator(kv.Value);
                W($"{kv.Key} {kv.Value}: ResolvedLanguage={g.ResolvedLanguage} InputScope={g.InputScope}");
            } catch (Exception e) { W($"{kv.Key} {kv.Value}: {e.GetType().Name}: {e.Message}"); }
        }
        // does it need time, or another thread model? Ask the same thing again and again, on this thread and on an STA thread.
        async Task Warm(string label, TextPredictionGenerator g) {
            for (int i = 0; i < 12; i++) {
                try {
                    var r = await g.GetNextWordCandidatesAsync(5, new string[0]);
                    var r2 = await g.GetCandidatesAsync("th", 5, TextPredictionOptions.Predictions, new string[0]);
                    W($"warm {label} #{i}: next=[{string.Join("|", r)}] th=[{string.Join("|", r2)}]");
                    if (r.Count > 0 && r2.Count > 0) return;
                } catch (Exception e) { W($"warm {label} #{i}: {e.GetType().Name} HResult=0x{e.HResult:x8} {e.Message}"); }
                await Task.Delay(1000);
            }
        }
        await Warm("en-US", new TextPredictionGenerator("en-US"));
        var sta = new TaskCompletionSource();
        var th = new Thread(() => { Warm("en-US/STA", new TextPredictionGenerator("en-US")).GetAwaiter().GetResult(); sta.SetResult(); });
        th.SetApartmentState(ApartmentState.STA); th.Start(); await sta.Task;
        // which calls fail, with a new generator for each (once one has failed, the others of that generator fail too)
        foreach (var input in new[] { "th", "I", "i", "a", "am", "sto", "Thank", "Th" }) {
            foreach (var mode in new[] { "arr0", "list0", "arr2", "list2" }) {
                foreach (var opt in new[] { TextPredictionOptions.Predictions, TextPredictionOptions.Predictions | TextPredictionOptions.Corrections }) {
                    foreach (var max in new[] { 3, 5 }) {
                        var gg = new TextPredictionGenerator("en-US");
                        IEnumerable<string> pv = mode == "arr0" ? new string[0] : mode == "list0" ? new List<string>() : mode == "arr2" ? new[] { "I", "am" } : new List<string> { "I", "am" };
                        try { var r = await gg.GetCandidatesAsync(input, (uint)max, opt, pv); W($"matrix '{input}' {mode} opt={(int)opt} max={max}: [{string.Join("|", r)}]"); }
                        catch (Exception e) { W($"matrix '{input}' {mode} opt={(int)opt} max={max}: FAIL 0x{e.HResult:x8}"); }
                    }
                }
            }
        }
        foreach (var mx in new[] { 1, 2, 3, 5 }) foreach (var pv in new[] { 0, 1, 3 }) {
            var gg = new TextPredictionGenerator("en-US");
            var prevw = new[] { "I", "am", "going" }.Take(pv).ToList();
            try { var r = await gg.GetNextWordCandidatesAsync((uint)mx, prevw); W($"nextmatrix max={mx} prev={pv}: [{string.Join("|", r)}]"); }
            catch (Exception e) { W($"nextmatrix max={mx} prev={pv}: FAIL 0x{e.HResult:x8}"); }
        }
        { var gg = new TextPredictionGenerator("en-US");
          foreach (var op in new[] { TextPredictionOptions.None, TextPredictionOptions.Predictions }) {
              try { var r = await gg.GetCandidatesAsync("th", 3, op, new string[0]); W($"stick opt={(int)op}: [{string.Join("|", r)}]"); }
              catch (Exception e) { W($"stick opt={(int)op}: FAIL 0x{e.HResult:x8}"); } } }
        // one generator, one call after another
        { var gg = new TextPredictionGenerator("en-US");
          foreach (var input in new[] { "th", "tho", "I", "th", "am", "sto" }) {
              try { var r = await gg.GetCandidatesAsync(input, 3, TextPredictionOptions.Predictions, new string[0]); W($"seq '{input}': [{string.Join("|", r)}]"); }
              catch (Exception e) { W($"seq '{input}': FAIL 0x{e.HResult:x8}"); } } }
        var samples = new[] { "", "I", "I ", "I am", "I am ", "I am going to the ", "I am going to the sto", "Thank", "Thank you for ", "Hello, ", "Hello,", "hel", "Hel", "teh", "recieve", "Do you know how to ", "The qui" };
        foreach (var kv in new[] { "en-US" }) {
            var g = new TextPredictionGenerator(kv);
            if (string.IsNullOrEmpty(g.ResolvedLanguage)) continue;
            foreach (var s in samples) {
                var (before, partial) = Split(s);
                foreach (var opt in new[] { TextPredictionOptions.None, TextPredictionOptions.Predictions, TextPredictionOptions.Corrections, TextPredictionOptions.Predictions | TextPredictionOptions.Corrections }) {
                    foreach (var np in new[] { 0, 2, 8 }) {
                        var prev = before.Count > np ? before.GetRange(before.Count - np, np) : before;
                        try {
                            if (partial.Length > 0) {
                                var r = await g.GetCandidatesAsync(partial, 5, opt, prev);
                                W($"[{s}] partial='{partial}' opt={(int)opt} prev={np}: {string.Join(" | ", r)}");
                            }
                        } catch (Exception e) { W($"[{s}] opt={(int)opt}: {e.GetType().Name} 0x{e.HResult:x8}: {e.Message}"); }
                    }
                }
                try {
                    if (partial.Length > 0) { var r1 = await g.GetCandidatesAsync(partial); W($"[{s}] GetCandidatesAsync(partial): {string.Join(" | ", r1)}"); var r2 = await g.GetCandidatesAsync(partial, 5); W($"[{s}] GetCandidatesAsync(partial,5): {string.Join(" | ", r2)}"); }
                    else foreach (var np in new[] { 0, 1, 2, 3, 8 }) { var prev = before.Count > np ? before.GetRange(before.Count - np, np) : before; var r = await g.GetNextWordCandidatesAsync(5, prev); W($"[{s}] next word prev={np}: {string.Join(" | ", r)}"); }
                } catch (Exception e) { W($"[{s}]: {e.GetType().Name}: {e.Message}"); }
            }
            // speed
            var t0 = DateTime.UtcNow;
            for (int i = 0; i < 200; i++) await g.GetCandidatesAsync("tho", 3, TextPredictionOptions.Predictions, new[] { "I", "am" });
            W($"200 calls: {(DateTime.UtcNow - t0).TotalMilliseconds:0} ms");
        }
        return 0;
    }

    // ---- ocr -------------------------------------------------------------------------------------

    static async Task<int> Ocr(string[] a) {
        var engine = Windows.Media.Ocr.OcrEngine.TryCreateFromUserProfileLanguages();
        if (engine == null) { Console.Error.WriteLine("no OCR engine"); return 1; }
        foreach (var path in a.Skip(1)) {
            var f = await Windows.Storage.StorageFile.GetFileFromPathAsync(Path.GetFullPath(path));
            using var st = await f.OpenAsync(Windows.Storage.FileAccessMode.Read);
            var dec = await Windows.Graphics.Imaging.BitmapDecoder.CreateAsync(st);
            var bmp = await dec.GetSoftwareBitmapAsync();
            var r = await engine.RecognizeAsync(bmp);
            Console.WriteLine(JsonSerializer.Serialize(new { file = Path.GetFileName(path), text = r.Text }, new JsonSerializerOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping }));
        }
        return 0;
    }

    // ---- strips: the words in many small pictures, each with its place (the hardware keyboard's suggestion strip is only a picture) ----

    static async Task<List<(string t, double x, double y, double w, double h)>> Words(Windows.Media.Ocr.OcrEngine engine, Windows.Graphics.Imaging.BitmapDecoder dec, double scale, double yOff) {
        var tr = new Windows.Graphics.Imaging.BitmapTransform { ScaledWidth = (uint)(dec.PixelWidth * scale), ScaledHeight = (uint)(dec.PixelHeight * scale), InterpolationMode = Windows.Graphics.Imaging.BitmapInterpolationMode.Fant };
        var bmp = await dec.GetSoftwareBitmapAsync(Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, Windows.Graphics.Imaging.BitmapAlphaMode.Premultiplied, tr, Windows.Graphics.Imaging.ExifOrientationMode.IgnoreExifOrientation, Windows.Graphics.Imaging.ColorManagementMode.DoNotColorManage);
        var r = await engine.RecognizeAsync(bmp);
        var l = new List<(string t, double x, double y, double w, double h)>();
        foreach (var line in r.Lines) foreach (var wd in line.Words)
            l.Add((wd.Text, Math.Round(wd.BoundingRect.X / scale, 1), Math.Round(wd.BoundingRect.Y / scale + yOff, 1), Math.Round(wd.BoundingRect.Width / scale, 1), Math.Round(wd.BoundingRect.Height / scale, 1)));
        return l;
    }

    static async Task<Windows.Graphics.Imaging.BitmapDecoder> PngDecoder(byte[] bgra, int w, int h) {
        var ms = new Windows.Storage.Streams.InMemoryRandomAccessStream();
        var en = await Windows.Graphics.Imaging.BitmapEncoder.CreateAsync(Windows.Graphics.Imaging.BitmapEncoder.PngEncoderId, ms);
        en.SetPixelData(Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, Windows.Graphics.Imaging.BitmapAlphaMode.Ignore, (uint)w, (uint)h, 96, 96, bgra);
        await en.FlushAsync();
        ms.Seek(0);
        return await Windows.Graphics.Imaging.BitmapDecoder.CreateAsync(ms);
    }

    /// predict strips <folder with png files> <out.jsonl> [scale]: for each picture {"f", "w": [[text, x, y, w, h], ...]} in the picture's own pixels.
    static async Task<int> Strips(string[] a) {
        var engine = Windows.Media.Ocr.OcrEngine.TryCreateFromUserProfileLanguages();
        if (engine == null) { Console.Error.WriteLine("no OCR engine"); return 1; }
        double scale = a.Length > 3 ? double.Parse(a[3], System.Globalization.CultureInfo.InvariantCulture) : 2.0;
        var enc = new JsonSerializerOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
        using var o = new StreamWriter(a[2], false, new UTF8Encoding(false)) { NewLine = "\n" };
        int k = 0;
        foreach (var path in Directory.GetFiles(a[1], "*.png").OrderBy(x => x, StringComparer.Ordinal)) {
            try {
                var f = await Windows.Storage.StorageFile.GetFileFromPathAsync(Path.GetFullPath(path));
                using var st = await f.OpenAsync(Windows.Storage.FileAccessMode.Read);
                var dec = await Windows.Graphics.Imaging.BitmapDecoder.CreateAsync(st);
                // passes: the picture at the given scale (the first one is `w`), at 3 and 4, and with the grey made dark at 3: words found by two of them are words
                var passes = new List<List<(string t, double x, double y, double w, double h)>>();
                passes.Add(await Words(engine, dec, scale, 0));
                passes.Add(await Words(engine, dec, 3, 0));
                passes.Add(await Words(engine, dec, 4, 0));
                int pw = (int)dec.PixelWidth, ph = (int)dec.PixelHeight;
                var bmp1 = await dec.GetSoftwareBitmapAsync(Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, Windows.Graphics.Imaging.BitmapAlphaMode.Premultiplied);
                var px = new byte[pw * ph * 4];
                bmp1.CopyToBuffer(System.Runtime.InteropServices.WindowsRuntime.WindowsRuntimeBufferExtensions.AsBuffer(px));
                // (a word at the edge of a picture is often lost: the same pictures with a white margin, and with the grey made dark)
                const int P = 24; int W2 = pw + 2 * P, H2 = ph + 2 * P;
                Func<byte[], bool, byte[]> padded = (src, stretch) => {
                    var d2 = new byte[W2 * H2 * 4]; Array.Fill(d2, (byte)255);
                    for (int y = 0; y < ph; y++) for (int x = 0; x < pw; x++) {
                        int i1 = (y * pw + x) * 4, i2 = ((y + P) * W2 + x + P) * 4; int v = (src[i1] + src[i1 + 1] + src[i1 + 2]) / 3;
                        if (stretch) v = v < 120 ? 0 : (v >= 235 ? 255 : (v - 120) * 255 / 115);
                        d2[i2] = (byte)v; d2[i2 + 1] = (byte)v; d2[i2 + 2] = (byte)v; d2[i2 + 3] = 255;
                    }
                    return d2;
                };
                Func<List<(string t, double x, double y, double w, double h)>, List<(string t, double x, double y, double w, double h)>> unpad = l => l.Select(q => (q.t, q.x - P, q.y - P, q.w, q.h)).ToList();
                var stretched = padded(px, true);
                var st1 = new byte[pw * ph * 4];
                for (int i = 0; i < pw * ph; i++) { int v = (px[i * 4] + px[i * 4 + 1] + px[i * 4 + 2]) / 3; v = v < 120 ? 0 : (v >= 235 ? 255 : (v - 120) * 255 / 115); st1[i * 4] = (byte)v; st1[i * 4 + 1] = (byte)v; st1[i * 4 + 2] = (byte)v; st1[i * 4 + 3] = 255; }
                passes.Add(await Words(engine, await PngDecoder(st1, pw, ph), 3, 0));
                var pd = await PngDecoder(padded(px, false), W2, H2);
                passes.Add(unpad(await Words(engine, pd, 3, 0)));
                var ps = await PngDecoder(stretched, W2, H2);
                passes.Add(unpad(await Words(engine, ps, 3, 0)));
                Func<List<(string t, double x, double y, double w, double h)>, List<object[]>> conv = l => l.Select(q => new object[] { q.t, q.x, q.y, q.w, q.h }).ToList();
                var words = conv(passes[0]);
                var wp = passes.Select(conv).ToList();
                // slots of the strip that no pass read: dark ink in the row of the strip, apart from the words found, that is not an emoji (coloured): read alone, big, with a margin
                var miss = new List<object[]>(); int unread = 0;
                // (the strip's row: the topmost row of words; when the band holds a line of the typed text it is below)
                var stripWords = words;
                if (words.Count > 0) { double topc = words.Min(q => (double)q[2] + (double)q[4] / 2); stripWords = words.Where(q => (double)q[2] + (double)q[4] / 2 - topc < 14).ToList(); }
                if (stripWords.Count > 0) {
                    int ry0 = Math.Max(0, (int)(stripWords.Min(q => (double)q[2]) - 5)), ry1 = Math.Min(ph, (int)(stripWords.Max(q => (double)q[2] + (double)q[4]) + 5));
                    var ink = new int[pw]; var colour = new int[pw];
                    for (int x = 0; x < pw; x++) for (int y = ry0; y < ry1; y++) {
                        int i1 = (y * pw + x) * 4; int bl = px[i1], g = px[i1 + 1], r = px[i1 + 2];
                        if (Math.Abs(r - bl) > 40) colour[x]++;
                        else if ((r + g + bl) / 3 < 150 && Math.Abs(r - g) < 14 && Math.Abs(g - bl) < 14) ink[x]++;
                    }
                    int cx = 0;
                    while (cx < pw) {
                        if (ink[cx] == 0) { cx++; continue; }
                        int c0 = cx, last = cx, n = 0, col = 0;
                        while (cx < pw && cx - last <= 12) { if (ink[cx] > 0) { last = cx; n += ink[cx]; } col += colour[cx]; cx++; }
                        int c1 = last;
                        bool covered = stripWords.Any(q => Math.Min((double)q[1] + (double)q[3], c1 + 1) - Math.Max((double)q[1], c0) > 0.3 * Math.Min((double)q[3], c1 + 1 - c0));
                        if (!covered && (n >= 14 || (c1 - c0 <= 2 && n >= 8)) && col * 4 < n && c1 - c0 >= 0) {
                            int yi0 = ry1, yi1 = ry0;   // the rows of the ink: the height of what is there (a flag's small letters are shorter than a word)
                            for (int y = ry0; y < ry1; y++) for (int x = c0; x <= c1; x++) { int i1 = (y * pw + x) * 4; if ((px[i1] + px[i1 + 1] + px[i1 + 2]) / 3 < 150) { yi0 = Math.Min(yi0, y); yi1 = Math.Max(yi1, y); } }
                            int cw = c1 - c0 + 1 + 2 * 14, chh = ry1 - ry0 + 2 * 14;
                            var cb = new byte[cw * chh * 4]; Array.Fill(cb, (byte)255);
                            for (int y = ry0; y < ry1; y++) for (int x = c0; x <= c1; x++) { int i1 = (y * pw + x) * 4, i2 = ((y - ry0 + 14) * cw + (x - c0 + 14)) * 4; cb[i2] = px[i1]; cb[i2 + 1] = px[i1 + 1]; cb[i2 + 2] = px[i1 + 2]; cb[i2 + 3] = 255; }
                            var cd = await PngDecoder(cb, cw, chh);
                            var got = await Words(engine, cd, 6, 0);
                            string txt = string.Join("", got.Select(q => q.t));
                            int cwid = c1 - c0 + 1, chgt = yi1 - yi0 + 1;
                            // a lone letter that OCR does not read alone: a stroke is I, a small round letter a, a tall wide one A; anything else tall that is not read: the strip is not read
                            if (txt.Length == 0 && cwid <= 3 && chgt >= 8) txt = "I";
                            else if (txt.Length == 0 && cwid <= 10) txt = chgt >= 9 ? "A" : "a";
                            else if (txt.Length == 0 && chgt >= 9) unread++;
                            if (txt.Length > 0) miss.Add(new object[] { txt, c0, yi0, c1 - c0 + 1, Math.Max(1, yi1 - yi0 + 1) });
                        }
                    }
                }
                o.Write(JsonSerializer.Serialize(new { f = Path.GetFileName(path), w = words, wp, miss, unread }, enc) + "\n");
            } catch (Exception e) { o.Write(JsonSerializer.Serialize(new { f = Path.GetFileName(path), error = e.Message }, enc) + "\n"); }
            if (++k % 500 == 0) Console.WriteLine($"{k} pictures");
        }
        Console.WriteLine($"{k} pictures read");
        return 0;
    }

    // ---- boxes: Edge's grey text, from pictures of the textarea ----

    const int Top = 24, Line = 29;   // the first text line's pixels start at y = 24 of the picture; a line is 29 px (22 px text)

    /// predict boxes <folder> <out.jsonl>: for each picture of the box {"f", "black_end", "band", "grey", "grey_w", "w": [[text, x, y, w, h, band], ...]}:
    /// the grey pixels (neutral, 95..175) right of the typed text on the caret's line or on lines below it, and the words OCR reads (3x).
    static async Task<int> Boxes(string[] a) {
        var engine = Windows.Media.Ocr.OcrEngine.TryCreateFromUserProfileLanguages();
        if (engine == null) { Console.Error.WriteLine("no OCR engine"); return 1; }
        const double scale = 3.0;
        var enc = new JsonSerializerOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
        using var o = new StreamWriter(a[2], false, new UTF8Encoding(false)) { NewLine = "\n" };
        int k = 0, dbg = 0;
        foreach (var path in Directory.GetFiles(a[1], "*.png").Where(x => !Path.GetFileName(x).StartsWith("ocr-input")).OrderBy(x => x, StringComparer.Ordinal)) {
            try {
                var f = await Windows.Storage.StorageFile.GetFileFromPathAsync(Path.GetFullPath(path));
                using var st = await f.OpenAsync(Windows.Storage.FileAccessMode.Read);
                var dec = await Windows.Graphics.Imaging.BitmapDecoder.CreateAsync(st);
                int w = (int)dec.PixelWidth, h = (int)dec.PixelHeight;
                var bmp1 = await dec.GetSoftwareBitmapAsync(Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, Windows.Graphics.Imaging.BitmapAlphaMode.Premultiplied);
                var px = new byte[w * h * 4];
                bmp1.CopyToBuffer(System.Runtime.InteropServices.WindowsRuntime.WindowsRuntimeBufferExtensions.AsBuffer(px));
                int bands = 4;
                var black = new int[bands]; Array.Fill(black, -1);
                var greyX = new List<int>[bands]; for (int b = 0; b < bands; b++) greyX[b] = new List<int>();
                for (int y = Top; y < Math.Min(h, Top + bands * Line); y++) {
                    int b = (y - Top) / Line, rr = (y - Top) % Line;   // the caret reaches below the line it is on: only the rows of the letters count
                    if (rr < 3 || rr > 27) continue;
                    for (int x = 18; x < w - 20; x++) {
                        int i = (y * w + x) * 4; int bl = px[i], g = px[i + 1], r = px[i + 2];
                        if (Math.Abs(r - g) > 10 || Math.Abs(g - bl) > 10) continue;
                        int v = (r + g + bl) / 3;
                        if (v < 70) { if (rr >= 6 && rr <= 24) black[b] = Math.Max(black[b], x); } else if (v >= 95 && v <= 175) greyX[b].Add(x);
                    }
                }
                int last = 0; for (int b = 0; b < bands; b++) if (black[b] >= 0) last = b;
                var gx = new List<int>();
                for (int b = 0; b < bands; b++) { if (b == last) gx.AddRange(greyX[b].Where(x => x > black[b] + 4)); else if (b > last) gx.AddRange(greyX[b]); }
                var words = new List<object[]>();
                var wp = new List<List<object[]>>();
                if (gx.Count > 40) {
                    // what OCR gets: the typed text and the grey text in grey levels, without the caret and the Tab key cap, three times as large
                    int y0 = Math.Max(0, Top - 3), y1 = Math.Min(h, Top + bands * Line + 6), ch = y1 - y0;
                    int gmax = gx.Max();
                    var clean = new byte[w * ch * 4];
                    for (int y = y0; y < y1; y++) for (int x = 0; x < w; x++) {
                        int i2 = (y * w + x) * 4; int bl = px[i2], g = px[i2 + 1], r = px[i2 + 2];
                        int v = (r + g + bl) / 3;
                        v = v < 150 ? 0 : (v >= 235 ? 255 : (v - 150) * 255 / 85);   // the grey text as dark as the typed text, for the reader
                        if (x < 18 || x >= w - 20) v = 255;
                        int band = (y - Top) / Line;
                        if (band >= last && x > gmax + 2) v = 255;                            // the Tab key cap after the grey text
                        if ((band == last || (band == last + 1 && (y - Top) % Line < 6)) && x >= black[last] - 1 && x <= black[last] + 1) v = 255;   // the caret
                        int o2 = ((y - y0) * w + x) * 4; clean[o2] = (byte)v; clean[o2 + 1] = (byte)v; clean[o2 + 2] = (byte)v; clean[o2 + 3] = 255;
                    }
                    // through a PNG in memory and the decoder's own scaling, as the pictures of the strip are read
                    using var ms = new Windows.Storage.Streams.InMemoryRandomAccessStream();
                    var enc2 = await Windows.Graphics.Imaging.BitmapEncoder.CreateAsync(Windows.Graphics.Imaging.BitmapEncoder.PngEncoderId, ms);
                    enc2.SetPixelData(Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, Windows.Graphics.Imaging.BitmapAlphaMode.Ignore, (uint)w, (uint)ch, 96, 96, clean);
                    await enc2.FlushAsync();
                    if (dbg < 3) {   // what OCR is given, for the first pictures (kept with the check)
                        ms.Seek(0); var db = new byte[ms.Size];
                        await ms.ReadAsync(System.Runtime.InteropServices.WindowsRuntime.WindowsRuntimeBufferExtensions.AsBuffer(db), (uint)ms.Size, Windows.Storage.Streams.InputStreamOptions.None);
                        File.WriteAllBytes(Path.Combine(a[1], "ocr-input-" + dbg + ".png"), db); dbg++;
                    }
                    ms.Seek(0);
                    var dec2 = await Windows.Graphics.Imaging.BitmapDecoder.CreateAsync(ms);
                    foreach (var sc in new[] { 3.0, 2.0, 4.0 }) {
                        var lst = new List<object[]>();
                        foreach (var q in await Words(engine, dec2, sc, y0)) lst.Add(new object[] { q.t, q.x, q.y, q.w, q.h, (int)Math.Floor((q.y + q.h / 2 - Top) / Line) });
                        wp.Add(lst);
                    }
                    words = wp[0];
                }
                o.Write(JsonSerializer.Serialize(new { f = Path.GetFileName(path), black_end = black[last], band = last, grey = gx.Count, grey_w = gx.Count > 0 ? gx.Max() - gx.Min() : 0, gmin = gx.Count > 0 ? gx.Min() : 0, gmax = gx.Count > 0 ? gx.Max() : 0, w = words, wp }, enc) + "\n");
            } catch (Exception e) { o.Write(JsonSerializer.Serialize(new { f = Path.GetFileName(path), error = e.Message }, enc) + "\n"); }
            if (++k % 500 == 0) Console.WriteLine($"{k} pictures");
        }
        Console.WriteLine($"{k} pictures read");
        return 0;
    }
}
