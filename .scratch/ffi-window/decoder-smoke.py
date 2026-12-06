import importlib.util
import json
import struct
import tempfile

spec = importlib.util.spec_from_file_location('tinystore_window_pyo3', '/perf/ffi-window/pyo3-target/release/libtinystore_window_pyo3.so')
addon = importlib.util.module_from_spec(spec)
spec.loader.exec_module(addon)

def frame(kind, stream, body, flags=1, method=0):
    return struct.pack('<IBBHI', len(body), kind, flags, method, stream) + body

with tempfile.TemporaryDirectory() as directory:
    connection = addon.open('/transfer/bin/libtinystore_ffi.so', directory, False)
    expected = 'v' * 128
    get = b'\x83\x01\xc3\x02\xc4\x82' + json.dumps(expected).encode() + b'\x03\xc4\x01' + b'1'
    has = b'\x81\x01\xc3'
    rounds = 0
    for operation, body, value in [('get', get, expected), ('has', has, True)]:
        data = frame(7, 0, struct.pack('<I', 17), 0) + frame(4, 3, body) + frame(4, 2, body)
        for size in range(1, len(data) + 2):
            responses = []
            credit = 0
            held = 0
            for at in range(0, len(data), size):
                chunk = bytearray(data[at:at + size])
                returned_credit, returned, held = connection.decode_chunk(chunk, len(chunk), operation)
                credit += returned_credit
                responses.extend(returned)
                chunk[:] = b'\x00' * len(chunk)
            assert credit == 17 and held == 0
            assert responses == [(3, value), (2, value)]
            rounds += 1
    for bad in [frame(4, 0, has), frame(4, 1, has, flags=0), frame(4, 1, has, method=1), frame(7, 1, b'abcd', flags=0)]:
        try:
            connection.decode_chunk(bad, len(bad), 'has')
        except ValueError:
            pass
        else:
            raise AssertionError('invalid frame accepted')
    connection.close()
    connection.close()
    try:
        connection.decode_chunk(b'', 0, 'get')
    except RuntimeError:
        pass
    else:
        raise AssertionError('decode on closed connection succeeded')
    print(json.dumps(dict(result='pass', fragmentation_rounds=rounds, input_reuse='owned values survive', malformed='rejected', close='safe')))
