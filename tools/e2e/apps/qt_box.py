"""A Qt text edit (or, with --password, a password line edit) for tools/e2e/ibus-apps.sh: `<out>/text`, `<out>/preedit`, `<out>/ready`.

  python3 qt_box.py <5|6> <out folder> [--password]

Uses the IBus input context plugin of Qt (QT_IM_MODULE=ibus). The pre-edit is what the plugin hands to `inputMethodEvent`.
"""
import os
import sys

version, out = sys.argv[1], sys.argv[2]
password = '--password' in sys.argv[3:]
os.makedirs(out, exist_ok=True)
if version == '5':
    from PyQt5.QtCore import QTimer
    from PyQt5.QtWidgets import QApplication, QLineEdit, QTextEdit
    PASSWORD = QLineEdit.Password
else:
    from PyQt6.QtCore import QTimer
    from PyQt6.QtWidgets import QApplication, QLineEdit, QTextEdit
    PASSWORD = QLineEdit.EchoMode.Password


def write(name, text):
    tmp = os.path.join(out, name + '.tmp')
    with open(tmp, 'w', encoding='utf-8') as f:
        f.write(text)
    os.replace(tmp, os.path.join(out, name))


def with_preedit(base):
    class Edit(base):
        def inputMethodEvent(self, e):
            write('preedit', e.preeditString())
            super().inputMethodEvent(e)
    return Edit


app = QApplication(sys.argv[:1])
# The dark theme, for the pictures (Fusion with a dark palette).
try:
    if version == '5':
        from PyQt5.QtGui import QColor, QPalette
        role, group = QPalette, QPalette
    else:
        from PyQt6.QtGui import QColor, QPalette
        role, group = QPalette.ColorRole, QPalette.ColorRole
    app.setStyle('Fusion')
    pal = QPalette()
    for name, colour in (('Window', '#2b2b2b'), ('WindowText', '#e6e6e6'), ('Base', '#1e1e1e'), ('Text', '#e6e6e6'), ('Button', '#3a3a3a'), ('ButtonText', '#e6e6e6'),
                         ('Highlight', '#3584e4'), ('HighlightedText', '#ffffff')):
        pal.setColor(getattr(role, name), QColor(colour))
    app.setPalette(pal)
except Exception:  # the palette is for the look only
    pass
if password:
    edit = with_preedit(QLineEdit)()
    edit.setEchoMode(PASSWORD)
    edit.textChanged.connect(lambda t: write('text', t))
else:
    edit = with_preedit(QTextEdit)()
    edit.textChanged.connect(lambda: write('text', edit.toPlainText()))
edit.setWindowTitle('Grayling test box')
edit.resize(420, 100)
write('text', '')
write('preedit', '')
edit.show()
edit.setFocus()
QTimer.singleShot(500, lambda: write('ready', 'yes'))
sys.exit(app.exec() if version == '6' else app.exec_())
