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
