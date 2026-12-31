// Registree guest answerer: the C#/.NET seat that runs inside LiberNT or
// Windows. It registers with the Go broker as the NT answerer and replies
// to held window-create requests with guest truth. The guest never creates
// the HWND; the host creates it after this answer returns.
using System.Net.Sockets;
using System.Text;
using System.Text.Json;

string addr = args.Length > 0 ? args[0] : "127.0.0.1:47610";
string seat = args.Length > 1 ? args[1] : "libernt";
string[] parts = addr.Split(':');
using var client = new TcpClient(parts[0], int.Parse(parts[1]));
using var stream = client.GetStream();
using var reader = new StreamReader(stream, Encoding.UTF8);

void Send(object frame)
{
    byte[] line = Encoding.UTF8.GetBytes(JsonSerializer.Serialize(frame) + "\n");
    stream.Write(line, 0, line.Length);
    stream.Flush();
}

Send(new { type = "hello", id = "guest-hello", role = "nt-answerer", seat });

string? line;
while ((line = reader.ReadLine()) != null)
{
    using var doc = JsonDocument.Parse(line);
    var root = doc.RootElement;
    if (!root.TryGetProperty("type", out var typeEl)) continue;
    if (typeEl.GetString() != "window_create_request") continue;

    string Get(string name) =>
        root.TryGetProperty(name, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString() ?? "" : "";

    string cls = Get("class");
    bool ok = cls.Length > 0;
    Send(new
    {
        type = "window_create_answer",
        id = Get("id"),
        window = Get("window"),
        @class = cls,
        title = Get("title"),
        ok,
        error = ok ? "" : "empty window class",
        fields = new Dictionary<string, string>
        {
            ["session"] = "1",
            ["style"] = "0xCF0000",
            ["answerer"] = "guest-answerer",
        },
    });
}
