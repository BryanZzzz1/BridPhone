#!/bin/sh
# Crea la webcam virtual "PhoneBridge" ahora y en cada arranque. Ejecutar con sudo.
set -e
echo 'options v4l2loopback video_nr=10 card_label=PhoneBridge exclusive_caps=1' > /etc/modprobe.d/phonebridge.conf
echo v4l2loopback > /etc/modules-load.d/phonebridge.conf
modprobe v4l2loopback video_nr=10 card_label=PhoneBridge exclusive_caps=1
echo "Webcam virtual lista."
