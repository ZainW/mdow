#!/usr/bin/env python3
"""A made-up agent for tools/motion.py: speaks the Agent Client Protocol on its stdin and stdout, knows no model and
uses no network. It answers every question with the same words, in one piece, and is then at it until it's stopped."""
import json
import sys
import time

MODELS = [(f"{maker}-{n}", f"{name} {n}") for maker, name, top in (("gpt", "GPT", 8), ("claude", "Claude", 6), ("gemini", "Gemini", 4)) for n in range(1, top)]
SETTINGS = [
    {"id": "model", "category": "model", "currentValue": "gpt-3", "options": [{"value": v, "name": n} for v, n in MODELS]},
    {"id": "effort", "category": "thought_level", "currentValue": "medium",
     "options": [{"value": v, "name": v.capitalize()} for v in ("low", "medium", "high")]},
]
REPLY = ("The harbour opens at six and closes when the last boat is in. Visitors tie up at the north wall, "
         "where the water is deepest, and sign the book in the office.\n\n- Bring your own lines\n- Keep the slip clear")


def say(**message):
    print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)


def main():
    for line in sys.stdin:
        asked = json.loads(line)
        method, number = asked.get("method"), asked.get("id")
        if method == "initialize":
            say(id=number, result={"protocolVersion": 1, "agentCapabilities": {}})
        elif method == "session/new":
            say(id=number, result={"sessionId": "made-up", "configOptions": SETTINGS})
        elif method == "session/prompt":
            # Until what the question set moving has come to rest.
            time.sleep(0.5)
            say(method="session/update", params={"sessionId": "made-up", "update": {
                "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": REPLY}}})
        elif number is not None and method:
            say(id=number, result={"configOptions": SETTINGS})


if __name__ == "__main__":
    main()
