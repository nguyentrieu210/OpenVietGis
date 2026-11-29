package org.openvietgis.secure

import android.Manifest
import android.app.Activity
import android.app.PendingIntent
import android.bluetooth.*
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.usb.*
import android.os.Build
import io.flutter.plugin.common.MethodChannel
import java.io.Closeable
import java.util.UUID
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicLong

/** Foreground, read-only paired SPP / USB CDC ACM transport. */
class GnssSerial(private val activity: Activity, private val channel: MethodChannel) {
    private val queue = ArrayBlockingQueue<ByteArray>(32)
    private val generation = AtomicLong()
    @Volatile private var resource: Closeable? = null
    @Volatile private var state = "closed"
    private val usb get() = activity.getSystemService(UsbManager::class.java)
    private val adapter get() = activity.getSystemService(BluetoothManager::class.java)?.adapter
    private fun allowed() = Build.VERSION.SDK_INT < 31 || activity.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED
    init { channel.setMethodCallHandler { call, result ->
        try {
            when (call.method) {
                "devices" -> {
                    val rows = mutableListOf<Map<String,String>>()
                    if (allowed()) adapter?.bondedDevices?.forEach {
                        if (it.type != BluetoothDevice.DEVICE_TYPE_LE)
                            rows.add(mapOf("id" to it.address, "name" to ((it.name ?: it.address) + " · SPP"), "kind" to "bluetooth"))
                        if (it.type == BluetoothDevice.DEVICE_TYPE_LE || it.type == BluetoothDevice.DEVICE_TYPE_DUAL)
                            rows.add(mapOf("id" to it.address, "name" to ((it.name ?: it.address) + " · BLE UART"), "kind" to "ble"))
                    }
                    usb.deviceList.values.filter { profile(it) != null }.forEach {
                        rows.add(mapOf("id" to it.deviceName, "name" to (it.productName ?: "USB CDC ACM"), "kind" to "usb"))
                    }
                    result.success(rows)
                }
                "bluetoothPermission" -> {
                    if (!allowed() && Build.VERSION.SDK_INT >= 31) activity.requestPermissions(arrayOf(Manifest.permission.BLUETOOTH_CONNECT), 7301)
                    result.success(allowed())
                }
                "open" -> {
                    val id = call.argument<String>("id") ?: error("id")
                    val kind = call.argument<String>("kind") ?: error("kind")
                    val baud = call.argument<Int>("baud") ?: 9600
                    close()
                    if (kind == "bluetooth") {
                        check(allowed())
                        val device = adapter?.bondedDevices?.firstOrNull { it.address == id } ?: error("device")
                        val socket = device.createRfcommSocketToServiceRecord(UUID.fromString("00001101-0000-1000-8000-00805f9b34fb"))
                        start(socket) { emit -> socket.connect(); val input = socket.inputStream
                            val buf = ByteArray(1024)
                            while (true) { val n = input.read(buf); if (n < 0) break; if (n > 0 && !emit(buf.copyOf(n))) break }
                        }
                        result.success("opening")
                    } else if (kind == "ble") {
                        check(allowed())
                        val device = adapter?.bondedDevices?.firstOrNull { it.address == id } ?: error("device")
                        openBle(device)
                        result.success("opening")
                    } else if (kind == "usb") {
                        val device = usb.deviceList[id] ?: error("device")
                        val (control, data, endpoint) = profile(device) ?: error("profile")
                        check(baud in listOf(9600, 115200))
                        if (!usb.hasPermission(device)) {
                            val intent = Intent("org.openvietgis.USB_GNSS_PERMISSION").setPackage(activity.packageName)
                            val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                            usb.requestPermission(device, PendingIntent.getBroadcast(activity, 7302, intent, flags))
                            result.success("permission_requested")
                        } else {
                            val conn = usb.openDevice(device) ?: error("open")
                            val closer = Closeable { conn.close() }
                            start(closer) { emit ->
                                check(conn.claimInterface(control, true)); check(conn.claimInterface(data, true))
                                val coding = byteArrayOf(baud.toByte(), (baud shr 8).toByte(), (baud shr 16).toByte(), (baud shr 24).toByte(), 0, 0, 8)
                                check(conn.controlTransfer(0x21, 0x20, 0, control.id, coding, 7, 1000) == 7)
                                check(conn.controlTransfer(0x21, 0x22, 3, control.id, null, 0, 1000) >= 0)
                                val buf = ByteArray(1024)
                                while (usb.deviceList.containsKey(id)) {
                                    val n = conn.bulkTransfer(endpoint, buf, buf.size, 500)
                                    if (!emit(if (n > 0) buf.copyOf(n) else ByteArray(0))) break
                                }
                            }
                            result.success("opening")
                        }
                    } else error("kind")
                }
                "read" -> result.success(mapOf("state" to state, "bytes" to (queue.poll() ?: ByteArray(0))))
                "close" -> { close(); result.success(null) }
                else -> result.notImplemented()
            }
        } catch (_: Exception) { close(); result.error("GNSS_SERIAL", "Device or permission unavailable", null) }
    } }
    // Explicitly supported Nordic UART notification profile, not generic
    // BLE scanning or arbitrary GATT command execution.
    private val uartService = UUID.fromString("6e400001-b5a3-f393-e0a9-e50e24dcca9e")
    private val uartTx = UUID.fromString("6e400003-b5a3-f393-e0a9-e50e24dcca9e")
    private val cccd = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
    private fun openBle(device: BluetoothDevice) {
        val epoch = generation.incrementAndGet()
        state = "opening"
        val callback = object : BluetoothGattCallback() {
            private fun fail(gatt: BluetoothGatt) {
                if (generation.get() == epoch) { state = "failed"; queue.clear() }
                try { gatt.disconnect() } catch (_: Exception) {}
                try { gatt.close() } catch (_: Exception) {}
            }
            override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
                if (generation.get() != epoch || status != BluetoothGatt.GATT_SUCCESS) { fail(gatt); return }
                if (newState == BluetoothProfile.STATE_CONNECTED) {
                    try { if (!gatt.discoverServices()) fail(gatt) } catch (_: Exception) { fail(gatt) }
                } else if (newState == BluetoothProfile.STATE_DISCONNECTED) { fail(gatt) }
            }
            override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
                if (generation.get() != epoch || status != BluetoothGatt.GATT_SUCCESS) { fail(gatt); return }
                try {
                    val tx = gatt.getService(uartService)?.getCharacteristic(uartTx) ?: error("uart")
                    check((tx.properties and BluetoothGattCharacteristic.PROPERTY_NOTIFY) != 0)
                    val descriptor = tx.getDescriptor(cccd) ?: error("cccd")
                    check(gatt.setCharacteristicNotification(tx, true))
                    val ok = if (Build.VERSION.SDK_INT >= 33)
                        gatt.writeDescriptor(descriptor, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE) == BluetoothStatusCodes.SUCCESS
                    else {
                        @Suppress("DEPRECATION")
                        descriptor.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                        @Suppress("DEPRECATION")
                        gatt.writeDescriptor(descriptor)
                    }
                    if (!ok) fail(gatt)
                } catch (_: Exception) { fail(gatt) }
            }
            override fun onDescriptorWrite(gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, status: Int) {
                if (generation.get() != epoch || status != BluetoothGatt.GATT_SUCCESS || descriptor.uuid != cccd || descriptor.characteristic.uuid != uartTx) { fail(gatt); return }
                state = "open"
            }
            private fun accept(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, bytes: ByteArray) {
                if (generation.get() != epoch || state != "open" || characteristic.uuid != uartTx || characteristic.service.uuid != uartService) return
                if (bytes.isEmpty()) return
                if (bytes.size > 1024 || !queue.offer(bytes.copyOf())) { fail(gatt); return }
            }
            @Deprecated("Pre Android 13 callback")
            override fun onCharacteristicChanged(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic) {
                if (Build.VERSION.SDK_INT < 33) accept(gatt, characteristic, characteristic.value ?: byteArrayOf())
            }
            override fun onCharacteristicChanged(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, value: ByteArray) {
                accept(gatt, characteristic, value)
            }
        }
        val gatt = device.connectGatt(activity, false, callback, BluetoothDevice.TRANSPORT_LE) ?: error("gatt")
        resource = Closeable { try { gatt.disconnect() } finally { gatt.close() } }
    }
    private fun profile(d: UsbDevice): Triple<UsbInterface, UsbInterface, UsbEndpoint>? {
        val interfaces = (0 until d.interfaceCount).map { d.getInterface(it) }
        val control = interfaces.singleOrNull { it.interfaceClass == 2 && it.interfaceSubclass == 2 } ?: return null
        val data = interfaces.singleOrNull { it.interfaceClass == 10 } ?: return null
        val ep = (0 until data.endpointCount).map { data.getEndpoint(it) }.singleOrNull {
            it.direction == UsbConstants.USB_DIR_IN && it.type == UsbConstants.USB_ENDPOINT_XFER_BULK
        } ?: return null
        return Triple(control, data, ep)
    }
    private fun start(handle: Closeable, run: ((ByteArray)->Boolean)->Unit) {
        val epoch = generation.incrementAndGet()
        resource = handle; state = "opening"
        Thread {
            try {
                run { bytes ->
                    if (generation.get() != epoch) false else {
                        state = "open"
                        if (bytes.isNotEmpty() && !queue.offer(bytes)) { state = "overflow"; false } else true
                    }
                }
            } catch (_: Exception) { if (generation.get() == epoch) state = "failed" }
            finally {
                try { handle.close() } catch (_: Exception) {}
                if (generation.get() == epoch) { if (state != "failed" && state != "overflow") state = "closed"; resource = null }
            }
        }.apply { name = "ovg-gnss-serial"; isDaemon = true; start() }
    }
    fun close() { generation.incrementAndGet(); try { resource?.close() } catch (_: Exception) {}; resource = null; queue.clear(); state = "closed" }
    fun dispose() { close(); channel.setMethodCallHandler(null) }
}
