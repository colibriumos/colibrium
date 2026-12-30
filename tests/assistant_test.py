"""Offline checks. Never run a signed-in agent in the test suite."""
import datetime
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import assistant as app


class Usage(unittest.TestCase):
    def test_claude(self):
        rows = app.claude_limits(
            "Current session: 2.5% used · resets 10:30pm (UTC)\n"
            "Current week (all models): 0% used\nCurrent week (Other): 19% used\n"
            "Current week: ..% used\nExtra usage: disabled")
        self.assertEqual([(r["label"], r["percent"]) for r in rows],
                         [("Session", 2.5), ("Weekly", 0), ("Other", 19)])
        reset = datetime.datetime.fromtimestamp(rows[0]["reset"], datetime.timezone.utc)
        self.assertEqual((reset.hour, reset.minute), (22, 30))
        self.assertIsNone(rows[1]["reset"])
        self.assertEqual(app.claude_limits("Sign in to continue"), [])

    def test_codex(self):
        week = dict(windowDurationMins=10080, usedPercent=11, resetsAt=123)
        bucket = dict(planType="plus", primary=week)
        self.assertEqual(app.codex_limits(dict(rateLimits=bucket)),
                         ("plus", [dict(label="Weekly", percent=11, reset=123)]))
        plan, rows = app.codex_limits({"rateLimitsByLimitId": {"codex": {
            "primary": dict(windowDurationMins=300, usedPercent=0), "secondary": week}}})
        self.assertEqual([r["label"] for r in rows], ["Session", "Weekly"])
        self.assertEqual(app.codex_limits({"rateLimits": {"primary": {}}}), (None, []))

    def test_copilot(self):
        def quota(**snapshot):
            return app.copilot_limits({"quotaSnapshots": {"premium_interactions": snapshot}})
        self.assertEqual(quota(remainingPercentage=75, tokenBasedBilling=True, resetDate="2026-09-01"),
                         ("AI credits", [dict(label="Monthly", percent=25, reset="2026-09-01")]))
        self.assertEqual(quota(usedRequests=1, entitlementRequests=10)[1][0]["percent"], 10)
        self.assertEqual(quota(isUnlimitedEntitlement=True), ("Unlimited", []))
        self.assertEqual(quota(remainingPercentage="NaN"), (None, []))
        self.assertEqual(quota(), (None, []))


class Assistant(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        for name in (*app.AGENTS, "unknown"):
            binary = self.root / name
            binary.touch(mode=0o700)
        env = patch.object(app, "environment", return_value={"PATH": directory.name, "COPILOT_HOME": directory.name})
        env.start()
        self.addCleanup(env.stop)
        guide = self.root / "guide"
        guide.write_bytes(subprocess.check_output(["sh", "scripts/assistant-guide"], cwd=ROOT))
        ref = patch.object(app, "GUIDE", guide)
        ref.start()
        self.addCleanup(ref.stop)

    def test_detection(self):
        (self.root / "pi").chmod(0o600)
        (self.root / "claude").unlink()
        self.assertEqual(app.handle({"action": "scan"}, self.root)["agents"], ["codex", "copilot", "hermes"])
        for action, agent in (("ask", "unknown"), ("ask", "pi"), ("run", "codex")):
            with self.assertRaises(app.Failure):
                app.handle(dict(action=action, agent=agent, turns=["question"]), self.root)

    def test_turns(self):
        for invalid in [[], ["x", "y"], [""], [4], ["x" * 16001], ["x"] * 15]:
            with self.assertRaises(app.Failure):
                app.prompt(invalid)

    def test_all_agents(self):
        skills = list(ROOT.glob(".agents/skills/colibrium-*/SKILL.md"))
        self.assertGreaterEqual(len(skills), 6)
        turns = ["first", "previous reply", "private prompt $(false)"]
        for name, flag in zip(app.AGENTS, ["--strict-mcp-config", "--ignore-user-config",
                                         "--disable-builtin-mcps", "--no-mcp", "--safe-mode"]):
            answer = '{"result":"yes"}' if name == "claude" else "yes"
            with self.subTest(agent=name), patch.object(app, "invoke", return_value=answer) as run, \
                    patch.object(app, "claude_account", return_value="max"), \
                    patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, b"", b"ChatGPT")):
                result = app.handle(dict(action="ask", agent=name, turns=turns), self.root)
                self.assertEqual(result, {"answer": "yes"})
                argv, _, _, data = run.call_args.args
                self.assertEqual(argv[0], str(self.root / name))
                self.assertIn(flag, argv)
                self.assertNotIn(turns[-1], " ".join(argv))
                for skill in skills:
                    self.assertIn(skill.read_text(), data)
                self.assertEqual(json.loads(data.splitlines()[-1]),
                                 [dict(role=r, text=t) for r, t in zip(["user", "assistant", "user"], turns)])

    def test_only_the_desktops_socket_gives_an_agent_tools(self):
        run = self.root / "run"
        socket = str(run / "clbr-assistant" / "0f8fad5b-d9cb-469f-a165-70867728950e.sock")
        clbr = self.root / "clbr"
        clbr.touch(mode=0o700)
        env = {"PATH": str(self.root), "XDG_RUNTIME_DIR": str(run)}
        with patch.object(app, "CLBR", clbr):
            self.assertEqual(app.tools(socket, env), socket)
            for odd in (None, 7, "", "relative.sock", str(run / "other.sock"), socket + "/x",
                        str(self.root / "clbr-assistant" / Path(socket).name),
                        socket.replace("0f8fad5b", "../../etc"), socket[:-5]):
                self.assertIsNone(app.tools(odd, env), odd)
            self.assertIsNone(app.tools(socket, {"PATH": str(self.root)}))
        # With no server beside the helper, nobody is said to act.
        with patch.object(app, "CLBR", self.root / "missing"):
            self.assertIsNone(app.tools(socket, env))
            self.assertEqual(app.handle({"action": "scan"}, self.root)["acts"], [])
        with patch.object(app, "CLBR", clbr), patch.object(app, "environment", return_value=env), \
                patch.object(app, "claude_account", return_value="max"), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, b"", b"ChatGPT")):
            self.assertEqual(app.handle({"action": "scan"}, self.root)["acts"], ["claude"])
            ask = dict(action="ask", turns=["make it darker"], socket=socket)
            with patch.object(app, "invoke", return_value='{"result":"done"}') as call:
                app.handle(dict(ask, agent="claude"), self.root)
                argv, _, _, data = call.call_args.args
                self.assertEqual(call.call_args.kwargs, {"timeout": 590})
                self.assertTrue(data.startswith(app.RULES_ACT))
                server = json.loads(argv[argv.index("--mcp-config") + 1])
                self.assertEqual(server, {"mcpServers": {"colibrium": {
                    "type": "stdio", "command": str(clbr), "args": ["mcp", socket]}}})
                # Its own tools stay off, and no server of the person's is read.
                self.assertEqual(argv[argv.index("--tools") + 1], "")
                self.assertEqual(argv[argv.index("--allowedTools") + 1], "mcp__colibrium")
                for flag in ("--restricted", "--strict-mcp-config", "--no-session-persistence"):
                    self.assertIn(flag, argv)
                self.assertEqual(argv[-1], "-p")
                # A socket named by anything but the desktop gives advice only.
                app.handle(dict(ask, agent="claude", socket="/tmp/evil.sock"), self.root)
                argv, _, _, data = call.call_args.args
                self.assertNotIn("--mcp-config", argv)
                self.assertTrue(data.startswith(app.RULES))
                self.assertEqual(call.call_args.kwargs, {"timeout": 100})
            with patch.object(app, "invoke", return_value="done") as call:
                app.handle(dict(ask, agent="codex"), self.root)
                argv, _, _, data = call.call_args.args
                self.assertNotIn(socket, " ".join(argv))
                self.assertTrue(data.startswith(app.RULES))

    def test_model_and_effort_overrides(self):
        flags = {"claude": "--effort", "codex": "-c", "copilot": "--reasoning-effort",
                 "pi": "--thinking", "hermes": "--reasoning"}
        for agent, flag in flags.items():
            with self.subTest(agent=agent):
                defaults = app.command(agent, agent, app.environment())
                self.assertNotIn("--model", defaults)
                self.assertNotIn('model_reasoning_effort="high"', defaults)
                if agent != "codex":
                    self.assertNotIn(flag, defaults)
                options = app.command(agent, agent, app.environment(), "test/model-2.0", "high")
                self.assertEqual(options[options.index("--model") + 1], "test/model-2.0")
                expected = 'model_reasoning_effort="high"' if agent == "codex" else "high"
                self.assertEqual(options[options.index(flag) + 1], expected)
        with patch.object(app, "invoke", return_value="reply") as run:
            app.handle(dict(action="ask", agent="pi", turns=["question"],
                            model="provider/name", effort="off"), self.root)
            self.assertIn("provider/name", run.call_args.args[0])
            self.assertIn("off", run.call_args.args[0])

    def test_invalid_overrides(self):
        with patch.object(app, "invoke") as invoke:
            for model, effort in [("--tools", ""), ("/tmp/path", ""), ("a/../b", ""),
                                  (["a"], ""), ("a b", ""), ("", "off"), ("", "high;"), ("", None)]:
                with self.assertRaises(app.Failure):
                    app.handle(dict(action="ask", agent="claude", model=model,
                                    effort=effort, turns=["question"]), self.root)
            invoke.assert_not_called()

    def test_cli_model_lists(self):
        claude = app.model_choices("claude", [
            dict(value="default", description="Example 2 · Fast", supportedEffortLevels=["low", "high"]),
            dict(value="example", displayName="Example", description="Example 2 · Fast"),
            dict(value="--foo", displayName="Invalid")])
        self.assertEqual(claude, [dict(id="", name="Example 2", efforts=["low", "high"]),
                                  dict(id="example", name="Example 2", efforts=[])])
        codex = app.model_choices("codex", [
            dict(id="one", displayName="One", isDefault=True, supportedReasoningEfforts=[
                dict(reasoningEffort="medium"), dict(reasoningEffort="persistent")]),
            dict(id="two", hidden=True)])
        self.assertEqual([m["id"] for m in codex], ["", "one"])
        self.assertEqual(codex[0]["efforts"], ["medium"])
        copilot = app.model_choices("copilot", [dict(id="auto"), dict(id="three", supportedReasoningEfforts=["low"])])
        self.assertEqual([m["efforts"] for m in copilot], [[], [], ["low"]])
        pi = app.model_choices("pi", [dict(provider="provider", id="model", reasoning=False)])
        self.assertEqual(pi[1]["id"], "provider/model")
        self.assertEqual(pi[1]["efforts"], [])

    def test_catalog_failure_keeps_usage(self):
        with patch.object(app, "local_models", side_effect=app.Failure("unavailable")), \
                patch.object(app, "claude_account", return_value="max"), \
                patch.object(app, "invoke", return_value='{"result":"Current session: 5% used"}'):
            result = app.usage("claude", "claude", {}, self.root)
            self.assertEqual(result["limits"][0]["percent"], 5)

    def test_no_api_key_fallback(self):
        with patch.object(app, "invoke", return_value='{"loggedIn":true,"authMethod":"api_key"}') as call:
            with self.assertRaises(app.Failure):
                app.handle(dict(action="ask", agent="claude", turns=["hello"]), self.root)
            self.assertEqual(call.call_count, 1)
            with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, b"API key", b"")):
                with self.assertRaises(app.Failure):
                    app.handle(dict(action="ask", agent="codex", turns=["hello"]), self.root)
            self.assertEqual(call.call_count, 1)


class Environment(unittest.TestCase):
    def test_keys(self):
        names = ("OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GITHUB_TOKEN", "GH_TOKEN", "ANTHROPIC_BASE_URL")
        with patch.dict(os.environ, dict.fromkeys(names, "test")):
            self.assertTrue(set(names).isdisjoint(app.environment()))


if __name__ == "__main__":
    unittest.main()
