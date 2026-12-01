import sys
sys.path.insert(0, __import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)), '..'))
from phone import Phone
p=Phone(sys.argv[1])
for r in p.scan(): print(r)
