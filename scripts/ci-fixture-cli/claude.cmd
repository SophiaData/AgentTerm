@echo off
rem CI-only stand-in. The app finds it because the file name is claude.
rem It is not Claude Code and it never reports a finished model run.
if /I "%~1"=="--version" (
  echo fixture-cli 0.0.0
  exit /b 0
)
echo fixture-cli: no model. This process stays open so a session can be linked.
echo fixture-cli: it does not run a task and does not report success.
:wait
ping -n 31 127.0.0.1 >nul
goto wait
