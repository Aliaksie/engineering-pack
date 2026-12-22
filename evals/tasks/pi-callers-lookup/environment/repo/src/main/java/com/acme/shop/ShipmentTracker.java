package com.acme.shop;

public class ShipmentTracker {
    public String describe(Shipment shipment) {
        return "shipment " + shipment.getLegacyStatus();
    }
}
