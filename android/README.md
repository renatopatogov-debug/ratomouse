# App Android (etapa 4)

Receberá `Message` pela rede e escolherá um `InputBackend`, nesta ordem:
1. Shizuku / ADB sem fio (cursor emulado, baixa latência)
2. Bluetooth HID (só com PC como host HID; avançado)
3. AccessibilityService (toques/gestos, sem cursor real)

O app envia `Capabilities` no `Hello` para o PC se adaptar.
