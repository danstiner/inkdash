#!/bin/zsh
# Flash the spike and capture its serial log to out/device.log for N seconds.
cd "$(dirname "$0")/firmware"
pkill -f "espflash monitor" 2>/dev/null; sleep 1
espflash flash -p /dev/cu.wchusbserial11130 --non-interactive -B 230400 --partition-table partitions.csv target/xtensa-esp32s3-espidf/release/firmware 2>&1 | tr '\r' '\n' | grep -E "Flashing has completed|rror" 
(espflash monitor -p /dev/cu.wchusbserial11130 --non-interactive > ../out/device.log 2>&1 &)
sleep ${1:-45}
tr '\r' '\n' < ../out/device.log | grep -v "^I (\|^$\|^load:\|^entry\|^mode:\|^SPIWP\|^Build:\|INFO"
