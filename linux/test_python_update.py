"""Checks that the OLD Python updater (from a released app.py) accepts the Linux package.
Usage:  <venv python> test_python_update.py <released app.py> <RubyDown-linux.zip>
Works in a temporary folder only; nothing of the real installation is touched."""
import ast, os, pathlib, shutil, subprocess, sys, tempfile, zipfile

app_py, package = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve()
tree = ast.parse(app_py.read_text(encoding='utf-8'))
func = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'apply_linux_update')
scope = {'zipfile': zipfile, 'subprocess': subprocess, 'sys': sys, 'shutil': shutil, 'Path': pathlib.Path}
exec(compile(ast.Module([func], []), str(app_py), 'exec'), scope)

work = pathlib.Path(tempfile.mkdtemp())
app_dir = work / 'app'
app_dir.mkdir()
(app_dir / 'main.py').write_text('print("old python app")\n')
scope['apply_linux_update'](work / 'RubyDown-linux.zip' if False else package, app_dir)
print('update applied; the folder now holds:', sorted(p.name for p in app_dir.iterdir()))
assert (app_dir / 'rubydown').is_file() and (app_dir / 'main.py').is_file()
print('OK: the old updater accepts the package. Folder:', app_dir)
