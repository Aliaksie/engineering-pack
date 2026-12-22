package com.acme.web;

public class OrderResponse {
    private final String id;
    private final String status;
    private final String legacyStatus;

    public OrderResponse(String id, String status, String legacyStatus) {
        this.id = id;
        this.status = status;
        this.legacyStatus = legacyStatus;
    }

    public String getId() {
        return id;
    }

    public String getStatus() {
        return status;
    }

    public String getLegacyStatus() {
        return legacyStatus;
    }
}
