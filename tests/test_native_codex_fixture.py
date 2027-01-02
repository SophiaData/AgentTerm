from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


def load_native_codex():
    path = ROOT / "scripts" / "check-native-codex.py"
    spec = importlib.util.spec_from_file_location("check_native_codex", path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class NativeCodexFixtureContract(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.native = load_native_codex()

    @staticmethod
    def title_request():
        return {
            "client_metadata": {
                "x-codex-turn-metadata": json.dumps({"thread_source": "thread_title"})
            },
            "tools": [],
            "text": {
                "format": {
                    "type": "json_schema",
                    "name": "codex_output_schema",
                    "strict": True,
                    "schema": {
                        "type": "object",
                        "properties": {
                            "title": {
                                "type": "string",
                                "minLength": 1,
                                "maxLength": 36,
                            }
                        },
                        "required": ["title"],
                        "additionalProperties": False,
                    },
                }
            },
            "input": [
                {
                    "type": "message",
                    "role": "user",
                    "content": [
                        {
                            "type": "input_text",
                            "text": (
                                "Generate a concise, single-line task title.\n\n"
                                "User prompt:\nE:\\project\\codex-first.md"
                            ),
                        }
                    ],
                }
            ],
        }

    def accepts(self, request):
        messages = self.native.response_messages(request)
        return self.native.ResponsesFixture.is_codex_thread_title_request(request, messages)

    def test_accepts_only_complete_codex_thread_title_request(self):
        request = self.title_request()
        self.assertTrue(self.accepts(request))

        omitted_tools = json.loads(json.dumps(request))
        omitted_tools.pop("tools")
        self.assertTrue(self.accepts(omitted_tools))

        with_environment_context = json.loads(json.dumps(request))
        with_environment_context["input"].insert(
            0,
            {
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": "<environment_context>fixture</environment_context>"}
                ],
            },
        )
        self.assertTrue(self.accepts(with_environment_context))

        missing_metadata = json.loads(json.dumps(request))
        missing_metadata["client_metadata"] = {}
        self.assertFalse(self.accepts(missing_metadata))

        wrong_source = json.loads(json.dumps(request))
        wrong_source["client_metadata"]["x-codex-turn-metadata"] = json.dumps(
            {"thread_source": "user"}
        )
        self.assertFalse(self.accepts(wrong_source))

        with_tools = json.loads(json.dumps(request))
        with_tools["tools"] = [{"type": "function", "name": "exec_command"}]
        self.assertFalse(self.accepts(with_tools))

        non_strict_schema = json.loads(json.dumps(request))
        non_strict_schema["text"]["format"]["strict"] = False
        self.assertFalse(self.accepts(non_strict_schema))

        reference_turn = json.loads(json.dumps(request))
        reference_turn["input"][0]["content"][0]["text"] = "E:\\project\\codex-first.md"
        self.assertFalse(self.accepts(reference_turn))

    def write_external_rollout(self, codex_home, records):
        sessions = codex_home / "sessions" / "2027" / "01" / "02"
        sessions.mkdir(parents=True)
        for index, record in enumerate(records):
            rollout = sessions / f"rollout-{index}.jsonl"
            if isinstance(record, str):
                rollout.write_text(record + "\n", encoding="utf-8")
            else:
                rollout.write_text(json.dumps(record) + "\n", encoding="utf-8")

    @staticmethod
    def external_session_meta(session_id, cwd):
        return {
            "type": "session_meta",
            "payload": {
                "id": session_id,
                "cwd": str(cwd),
                "timestamp": "2027-01-02T12:00:00.000Z",
            },
        }

    def test_external_codex_history_session_id_accepts_one_matching_rollout(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            codex_home = root / "codex"
            project = root / "project"
            project.mkdir()
            self.write_external_rollout(
                codex_home,
                [self.external_session_meta("session-123", project)],
            )

            self.assertEqual(
                self.native.external_codex_history_session_id(codex_home, project),
                "session-123",
            )

    def test_external_codex_history_session_id_rejects_mismatched_cwd(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            codex_home = root / "codex"
            project = root / "project"
            other = root / "other"
            project.mkdir()
            other.mkdir()
            self.write_external_rollout(
                codex_home,
                [self.external_session_meta("session-123", other)],
            )

            with self.assertRaisesRegex(RuntimeError, "isolated fixture project"):
                self.native.external_codex_history_session_id(codex_home, project)

    def test_external_codex_history_session_id_requires_exactly_one_rollout(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            codex_home = root / "codex"
            project = root / "project"
            project.mkdir()
            self.write_external_rollout(
                codex_home,
                [
                    self.external_session_meta("session-1", project),
                    self.external_session_meta("session-2", project),
                ],
            )

            with self.assertRaisesRegex(RuntimeError, "exactly one real Codex rollout"):
                self.native.external_codex_history_session_id(codex_home, project)

    def test_external_codex_history_session_id_rejects_non_meta_first_line(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            codex_home = root / "codex"
            project = root / "project"
            project.mkdir()
            self.write_external_rollout(
                codex_home,
                [{"type": "event_msg", "payload": {}}],
            )

            with self.assertRaisesRegex(RuntimeError, "did not begin with session_meta"):
                self.native.external_codex_history_session_id(codex_home, project)


if __name__ == "__main__":
    unittest.main()
