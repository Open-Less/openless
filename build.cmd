@echo off
setlocal
node "%~dp0scripts\cicd\cli.mjs" %*
exit /b %ERRORLEVEL%
