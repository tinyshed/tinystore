import importlib.util
import json
import struct
import tempfile

spec = importlib.util.spec_from_file_location('tinystore_window_pyo3', '/perf/ffi-window/pyo3-target/release/libtinystore_window_pyo3.so')
addon = importlib.util.module_from_spec(spec)
spec.loader.exec_module(addon)

with tempfile.TemporaryDirectory() as directory:
    connection = addon.open('/transfer/bin/libtinystore_ffi.so', directory, False)
    cases = 0
    for method in [0x102, 0x103]:
        for handle in [1, 127]:
            for first, count, key in [(2, 1, 0), (4, 64, 99998), (1, 1024, 99999), (0xfffffff0, 16, 123456), (1, 0, 0)]:
                output = bytearray([0xa5] * (count * 28 + 16))
                written = connection.write_requests(output, first, count, key, handle, method)
                reference = b''.join(struct.pack('<IBBHI', 16, 3, 1, method, first + i)
                    + bytes([0x83, 1, handle, 2, 0x90, 3, 0xa9])
                    + f'k{(key + i) % 100000:08d}'.encode() for i in range(count))
                assert written == count * 28
                assert output[:written] == reference
                assert output[written:] == b'\xa5' * 16
                cases += 1
    invalid = [
        (bytearray(28), 0, 1, 0, 1, 0x102),
        (bytearray(28), 1, 1025, 0, 1, 0x102),
        (bytearray(56), 0xffffffff, 2, 0, 1, 0x102),
        (bytearray(27), 1, 1, 0, 1, 0x102),
        (bytes(28), 1, 1, 0, 1, 0x102),
        (memoryview(bytearray(56))[::2], 1, 1, 0, 1, 0x102),
        (bytearray(28), 1, 1, 0, 0, 0x102),
        (bytearray(28), 1, 1, 0, 128, 0x102),
        (bytearray(28), 1, 1, 0, 1, 0x104),
    ]
    for arguments in invalid:
        try:
            connection.write_requests(*arguments)
        except (ValueError, BufferError):
            pass
        else:
            raise AssertionError('invalid encoder input accepted')
    connection.close()
    print(json.dumps(dict(result='pass', reference_cases=cases, invalid_cases=len(invalid), bounds='sentinel intact', methods='get/has', key_wrap='checked')))
