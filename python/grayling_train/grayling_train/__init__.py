"""Grayling's trainer: personalises the small model on what the person writes (PyTorch)."""
import os as _os

# The trainer shares its work out over the threads it is given (--threads). A BLAS library that starts its own threads for
# every product on top of that oversubscribes the processor. Each product runs on one thread unless the environment says otherwise; this has to happen before NumPy is first
# imported, which is why it is here (train.py imports this package first; its PyTorch threads are set with its own --threads and
# OMP_NUM_THREADS).
for _k in ('OPENBLAS_NUM_THREADS', 'MKL_NUM_THREADS', 'OMP_NUM_THREADS'):
    _os.environ.setdefault(_k, '1')

# PyTorch's oneDNN layer and oneDNN itself each keep a compiled primitive for every shape of tensor they meet, and a training batch, padded
# to its own longest sequence, is a new shape at almost every step: the processor's memory crept up by about 0.9 GB in 28 steps. Held to a
# few, it stays flat, in the same time and with the same numbers. Both are read when torch first needs them: set here, before it is imported;
# a value from outside is kept.
_os.environ.setdefault('LRU_CACHE_CAPACITY', '1')
_os.environ.setdefault('ONEDNN_PRIMITIVE_CACHE_CAPACITY', '8')
