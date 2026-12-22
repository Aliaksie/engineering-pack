package com.acme.shop;

public class Shipment {
    private final String legacyStatus;

    public Shipment(String legacyStatus) {
        this.legacyStatus = legacyStatus;
    }

    public String getLegacyStatus() {
        return legacyStatus;
    }
}
