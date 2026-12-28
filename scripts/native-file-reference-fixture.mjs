import { createServer } from "node:http";

const port = Number(process.argv[2]);
const server = createServer(async (request, response) => {
  if (request.method !== "POST" || !request.url.startsWith("/v1/messages")) {
    response.writeHead(404).end();
    return;
  }
  for await (const _chunk of request) {
  }
  const answer = "AT-NATIVE-FILE-REFERENCE-FIXTURE";
  const events = [
    {
      type: "message_start",
      message: {
        id: "msg_fixture",
        type: "message",
        role: "assistant",
        content: [],
        stop_reason: null,
        stop_sequence: null,
        usage: { input_tokens: 1, output_tokens: 1 },
      },
    },
    {
      type: "content_block_start",
      index: 0,
      content_block: { type: "text", text: "" },
    },
    {
      type: "content_block_delta",
      index: 0,
      delta: { type: "text_delta", text: answer },
    },
    { type: "content_block_stop", index: 0 },
    {
      type: "message_delta",
      delta: { stop_reason: "end_turn", stop_sequence: null },
      usage: { input_tokens: 1, output_tokens: 1 },
    },
    { type: "message_stop" },
  ];
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  for (const event of events) {
    response.write(
      "event: " + event.type + "\\ndata: " + JSON.stringify(event) + "\\n\\n",
    );
  }
  response.end();
});
server.listen(port, "127.0.0.1", () => console.log("fixture-ready:" + port));
