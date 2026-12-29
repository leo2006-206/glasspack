@echo off
chcp 65001 >nul
cd /d "%~dp0"
if not exist run.py echo Please unpack the whole ZIP file first, then start this again.& goto end
set "PY="
set RC=1
for %%p in ("py -3" "python" "python3") do if not defined PY (%%~p -c "import sys; sys.exit(sys.version_info < (3,10))" >nul 2>nul && set "PY=%%~p")
if not defined PY echo Python 3.10 or later is needed: https://www.python.org/downloads/ (or: winget install Python.Python.3.13)& goto end
%PY% run.py --stick %1
set RC=%errorlevel%
:end
if not defined GT_NO_PAUSE pause
exit /b %RC%
